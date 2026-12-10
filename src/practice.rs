use crate::{
    community,
    community_book::{Changes, Room},
    now,
    store::{storage_error, Error},
    Shared,
};
use axum::{extract::State, http::StatusCode, Json};
use rand::{rngs::OsRng, RngCore};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::sync::atomic::{AtomicBool, Ordering};

pub const HOUR: i64 = 3600;
pub const TICK: i64 = 4;

/// Set once at startup when the server drives the automated desk on a fixed cadence.
/// Visitor requests then only read the desk, so its on-chain volume does not depend on traffic.
static SCHEDULED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub every: i64,
    pub burst: u32,
}

impl Schedule {
    /// `LINEHOLT_PRACTICE_CADENCE` seconds (60..=86400; unset or 0 keeps visitor-driven ticks)
    /// and `LINEHOLT_PRACTICE_BURST` automated ticks per run (1..=8, default 2).
    pub fn parse(cadence: Option<&str>, burst: Option<&str>) -> Result<Option<Self>, String> {
        let every = match cadence.map(str::trim) {
            None | Some("") | Some("0") => return Ok(None),
            Some(v) => v
                .parse::<i64>()
                .ok()
                .filter(|v| (60..=86_400).contains(v))
                .ok_or("LINEHOLT_PRACTICE_CADENCE must be 0 or 60..=86400 seconds")?,
        };
        let burst = match burst.map(str::trim) {
            None | Some("") => 2,
            Some(v) => v
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=8).contains(v))
                .ok_or("LINEHOLT_PRACTICE_BURST must be 1..=8")?,
        };
        Ok(Some(Self { every, burst }))
    }
    /// Next run strictly after `t`, ten minutes past a cadence boundary (for cadences above
    /// ten minutes), so each hourly round opens after its start and settles at its close.
    pub fn next_run(&self, t: i64) -> i64 {
        let offset = 600 % self.every;
        ((t - offset).div_euclid(self.every) + 1) * self.every + offset
    }
}

/// Run the automated desk forever: `burst` consecutive ticks every `every` seconds.
pub async fn drive(pool: SqlitePool, schedule: Schedule) {
    SCHEDULED.store(true, Ordering::Relaxed);
    loop {
        let t = now();
        let at = schedule.next_run(t);
        tokio::time::sleep(std::time::Duration::from_secs((at - t) as u64)).await;
        for i in 0..schedule.burst {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(TICK as u64 * 1000 + 250))
                    .await;
            }
            if let Err(error) = advance(&pool, now()).await {
                eprintln!("Automated practice desk: {}", error.1);
            }
        }
    }
}

pub async fn init(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS practice_live(singleton INTEGER PRIMARY KEY CHECK(singleton=1),
        room TEXT NOT NULL, feed TEXT NOT NULL)",
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS community_requests_room ON community_requests(room)")
        .execute(pool)
        .await?;
    Ok(())
}
pub(crate) async fn publish(conn: &mut SqliteConnection, room: &Room, t: i64) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO practice_live(singleton,room,feed) VALUES(1,?,?)
        ON CONFLICT(singleton) DO UPDATE SET room=excluded.room,feed=excluded.feed",
    )
    .bind(&room.listing.id)
    .bind(room.feed(t).to_string())
    .execute(conn)
    .await?;
    Ok(())
}
pub async fn observe(app: &Shared, t: i64) -> Result<(), Error> {
    if SCHEDULED.load(Ordering::Relaxed) {
        return Ok(());
    }
    // A request can advance only the present slot. Concurrent viewers share a single update.
    let slot = t.div_euclid(TICK);
    let mut last = app.practice_slot.lock().await;
    if last.is_none_or(|cached| slot > cached) {
        advance(&app.db, t).await?;
        *last = Some(slot);
    }
    Ok(())
}
pub async fn feed(State(app): State<Shared>) -> Result<Json<Value>, Error> {
    observe(&app, now()).await?;
    let snapshot: Option<String> =
        sqlx::query_scalar("SELECT feed FROM practice_live WHERE singleton=1")
            .fetch_optional(&app.db)
            .await?;
    let mut feed: Value = serde_json::from_str(&snapshot.ok_or(Error(
        StatusCode::SERVICE_UNAVAILABLE,
        "The practice market is opening.",
    ))?)
    .map_err(storage_error)?;
    feed["serverTime"] = now().into();
    Ok(Json(feed))
}
async fn settle(tx: &mut SqliteConnection, room: &mut Room, t: i64) -> Result<(), Error> {
    let result = room
        .practice
        .as_ref()
        .ok_or(Error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Practice round state is unavailable.",
        ))?
        .outcome();
    let mut changes = Changes::default();
    room.settle(result, &mut changes)?;
    room.version += 1;
    room.practice.as_mut().expect("round settled").updated_at = t;
    community::save(tx, room, changes, t).await?;
    Ok(())
}
pub async fn settle_due(pool: &SqlitePool, t: i64) -> Result<(), Error> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT r.id FROM practice_live p JOIN community_rooms r ON r.id=p.room
        WHERE p.singleton=1 AND r.settled=0 AND r.close_at<=?",
    )
    .bind(t)
    .fetch_optional(pool)
    .await?;
    if let Some(id) = id {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut room = community::load(&mut tx, &id).await?;
        if room.result.is_none() && room.listing.close_at <= t {
            settle(&mut tx, &mut room, t).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}
pub async fn advance(pool: &SqlitePool, t: i64) -> Result<(), Error> {
    let start = t.div_euclid(HOUR) * HOUR;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let previous: Option<String> =
        sqlx::query_scalar("SELECT room FROM practice_live WHERE singleton=1")
            .fetch_optional(&mut *tx)
            .await?;
    let mut active = None;
    if let Some(id) = previous {
        let mut room = community::load(&mut tx, &id).await?;
        if start < room.listing.created_at {
            return Ok(());
        }
        if room.listing.created_at == start {
            active = Some(room);
        } else if room.result.is_none() {
            settle(&mut tx, &mut room, t).await?;
        }
    }
    let mut room = match active {
        Some(room) => room,
        None => {
            // Receipts for the active and two prior rounds permit safe retry while limiting storage.
            sqlx::query(
                "DELETE FROM community_requests WHERE room IN (SELECT id FROM community_rooms
                WHERE creator='@practice' AND settled=1 AND close_at<=?)",
            )
            .bind(start - 2 * HOUR)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM community_rooms WHERE creator='@practice' AND settled=1 AND close_at<=?")
                .bind(start-7*24*HOUR).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM community_wallets WHERE expires<? AND reserved=0
                AND NOT EXISTS(SELECT 1 FROM community_portfolios p WHERE p.owner=community_wallets.owner)")
                .bind(start-7*24*HOUR).execute(&mut *tx).await?;
            let mut seed = [0u8; 32];
            OsRng.try_fill_bytes(&mut seed).map_err(|_| {
                Error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Could not open a committed practice round.",
                )
            })?;
            Room::new_round(format!("7072616374696365{:08x}", start / HOUR), start, seed)
        }
    };
    let mut changes = Changes::default();
    if room.pulse(t, &mut changes)? {
        community::save(&mut tx, &room, changes, t).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests;
