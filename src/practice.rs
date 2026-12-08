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

pub const HOUR: i64 = 3600;
pub const TICK: i64 = 4;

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
