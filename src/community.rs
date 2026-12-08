use crate::community_book::{invalid, Cash, Changes, LimitOrder, Listing, Room, VOID_DELAY};
use crate::engine::ResultFixture;
use crate::{
    cookie, now, posted_json,
    store::{self, storage_error, Error},
    Shared,
};
use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, Path, State},
    http::{HeaderMap, StatusCode, Uri},
    Json,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{SqliteConnection, SqlitePool};

pub async fn init(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS community_rooms(
        id TEXT PRIMARY KEY,creator TEXT NOT NULL,close_at INTEGER NOT NULL,listed_at INTEGER NOT NULL,
        settled INTEGER NOT NULL,body TEXT NOT NULL,meta TEXT NOT NULL) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS community_due ON community_rooms(settled,close_at);
        CREATE TABLE IF NOT EXISTS community_wallets(
        owner TEXT PRIMARY KEY,available INTEGER NOT NULL CHECK(available>=0),
        reserved INTEGER NOT NULL CHECK(reserved>=0),expires INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS community_portfolios(
        owner TEXT NOT NULL REFERENCES community_wallets(owner) ON DELETE CASCADE,
        room TEXT NOT NULL REFERENCES community_rooms(id) ON DELETE CASCADE,holdings TEXT NOT NULL,
        PRIMARY KEY(owner,room)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS community_requests(
        owner TEXT NOT NULL REFERENCES community_wallets(owner) ON DELETE CASCADE,request_id TEXT NOT NULL,
        room TEXT NOT NULL,digest BLOB NOT NULL,at INTEGER NOT NULL,PRIMARY KEY(owner,request_id)) WITHOUT ROWID;")
        .execute(db).await?;
    Ok(())
}
const START: i64 = 1_000_000;
const DAY: i64 = 86400;
const MISSING: Error = Error(StatusCode::NOT_FOUND, "This community event was not found.");
struct Viewer {
    owner: String,
    expires: i64,
}
async fn viewer(db: &SqlitePool, h: &HeaderMap, t: i64) -> Result<Viewer, Error> {
    let key = store::key(cookie(h).ok_or(store::UNAUTHORIZED)?);
    let expires = sqlx::query_scalar("SELECT expires FROM sessions WHERE id=? AND expires>?")
        .bind(&key)
        .bind(t)
        .fetch_optional(db)
        .await?
        .ok_or(store::UNAUTHORIZED)?;
    Ok(Viewer {
        owner: hex::encode(key),
        expires,
    })
}
async fn wallet(db: &mut SqliteConnection, owner: &str) -> Result<Cash, Error> {
    let (available, reserved): (i64, i64) =
        sqlx::query_as("SELECT available,reserved FROM community_wallets WHERE owner=?")
            .bind(owner)
            .fetch_optional(db)
            .await?
            .unwrap_or((START, 0));
    Ok(Cash {
        available,
        reserved,
    })
}
pub(crate) async fn load(db: &mut SqliteConnection, id: &str) -> Result<Room, Error> {
    let body: String = sqlx::query_scalar("SELECT body FROM community_rooms WHERE id=?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(MISSING)?;
    serde_json::from_str(&body).map_err(storage_error)
}
pub(crate) async fn save(
    db: &mut SqliteConnection,
    r: &Room,
    changes: Changes,
    t: i64,
) -> Result<(), Error> {
    crate::tape::append(db, &r.listing.id, None, &changes.1, t).await?;
    let mut meta = r.meta("", t);
    if r.practice.is_some() && r.result.is_none() {
        crate::practice::publish(db, r, t).await?;
    }
    if let Some(fields) = meta.as_object_mut() {
        fields.remove("rules");
        fields.remove("source");
    }
    sqlx::query("INSERT INTO community_rooms(id,creator,close_at,listed_at,settled,body,meta) VALUES(?,?,?,?,?,?,?)
        ON CONFLICT(id) DO UPDATE SET settled=excluded.settled,body=excluded.body,meta=excluded.meta")
        .bind(&r.listing.id).bind(&r.listing.creator).bind(r.listing.close_at).bind(r.listing.created_at)
        .bind(r.result.is_some()).bind(serde_json::to_string(r).map_err(storage_error)?)
        .bind(meta.to_string()).execute(&mut *db).await?;
    for (owner, c) in changes.0 {
        let result = sqlx::query(
            "UPDATE community_wallets SET available=available+?,reserved=reserved+? WHERE owner=?",
        )
        .bind(c.available)
        .bind(c.reserved)
        .bind(&owner)
        .execute(&mut *db)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not reconcile the community paper wallet.",
            ));
        }
        if let Some(holdings) = r.portfolio(&owner) {
            sqlx::query(
                "INSERT INTO community_portfolios(owner,room,holdings) VALUES(?,?,?)
                ON CONFLICT(owner,room) DO UPDATE SET holdings=excluded.holdings",
            )
            .bind(&owner)
            .bind(&r.listing.id)
            .bind(holdings.to_string())
            .execute(&mut *db)
            .await?;
        } else {
            sqlx::query("DELETE FROM community_portfolios WHERE owner=? AND room=?")
                .bind(&owner)
                .bind(&r.listing.id)
                .execute(&mut *db)
                .await?;
        }
    }
    Ok(())
}
async fn expire_due(db: &SqlitePool, t: i64) -> Result<(), Error> {
    let cutoff = t - VOID_DELAY;
    let overdue: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM community_rooms WHERE creator!='@practice' AND settled=0 AND close_at<=?)",
    )
    .bind(cutoff)
    .fetch_one(db)
    .await?;
    if !overdue {
        return Ok(());
    }
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let ids:Vec<String>=sqlx::query_scalar("SELECT id FROM community_rooms WHERE creator!='@practice' AND settled=0 AND close_at<=? ORDER BY close_at LIMIT 384")
        .bind(cutoff).fetch_all(&mut *tx).await?;
    for id in ids {
        let mut r = load(&mut tx, &id).await?;
        let mut changes = Changes::default();
        r.settle(ResultFixture::Void, &mut changes)?;
        r.version += 1;
        save(&mut tx, &r, changes, t).await?;
    }
    tx.commit().await?;
    Ok(())
}
fn validate_id(id: &str) -> Result<(), Error> {
    if id.len() != 24 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(MISSING);
    }
    Ok(())
}
pub async fn catalog(State(app): State<Shared>, h: HeaderMap) -> Result<Json<Value>, Error> {
    let t = now();
    let v = viewer(&app.db, &h, t).await?;
    expire_due(&app.db, t).await?;
    let mut tx = app.db.begin().await?;
    let rows: Vec<(String, String, i64, bool, Option<String>)> = sqlx::query_as(
        "SELECT r.meta,r.creator,r.close_at,r.settled,p.holdings
        FROM community_rooms r LEFT JOIN community_portfolios p ON p.room=r.id AND p.owner=?
        WHERE r.creator!='@practice' OR r.settled=0
        ORDER BY r.listed_at DESC,r.id DESC LIMIT ?",
    )
    .bind(&v.owner)
    .bind(crate::capacity::current().rooms + 1)
    .fetch_all(&mut *tx)
    .await?;
    let mut portfolio = Vec::new();
    let mut events = Vec::with_capacity(rows.len());
    for (text, creator, close, settled, holdings) in rows {
        let mut m: Value = serde_json::from_str(&text).map_err(storage_error)?;
        m["isCreator"] = json!(creator == v.owner);
        if !settled && t >= close {
            m["status"] = json!("closed");
        }
        if let Some(holdings) = holdings {
            let mut row: Value = serde_json::from_str(&holdings).map_err(storage_error)?;
            for key in ["id", "title", "status", "result", "lastPrice"] {
                row[key] = m[key].clone();
            }
            portfolio.push(row);
        }
        events.push(m);
    }
    let w = wallet(&mut tx, &v.owner).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"events":events,"wallet":w,"portfolio":portfolio,"serverTime":t}),
    ))
}
pub async fn get_room(
    State(app): State<Shared>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>, Error> {
    validate_id(&id)?;
    let t = now();
    let v = viewer(&app.db, &h, t).await?;
    if id.starts_with("7072616374696365") {
        crate::practice::observe(&app, t).await?;
    }
    expire_due(&app.db, t).await?;
    let mut tx = app.db.begin().await?;
    let r = load(&mut tx, &id).await?;
    let w = wallet(&mut tx, &v.owner).await?;
    tx.commit().await?;
    Ok(Json(r.detail(&v.owner, &w, t)))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Publish {
    request_id: String,
    title: String,
    question: String,
    rules: String,
    source: String,
    close_at: i64,
}
impl Publish {
    fn listing(&self, viewer: &Viewer, t: i64) -> Result<Listing, Error> {
        fn field(s: &str, min: usize, max: usize, msg: &'static str) -> Result<String, Error> {
            let s = s.trim();
            if !(min..=max).contains(&s.chars().count())
                || s.chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r')
            {
                return Err(invalid(msg));
            }
            Ok(s.into())
        }
        let source = self.source.trim();
        let uri: Uri = source
            .parse()
            .map_err(|_| invalid("Enter an HTTPS URL or a local evidence path."))?;
        let local = source.starts_with('/')
            && !source.starts_with("//")
            && uri.authority().is_none()
            && uri.scheme().is_none();
        let remote = uri.scheme_str() == Some("https")
            && uri
                .authority()
                .is_some_and(|a| !a.host().is_empty() && !a.as_str().contains('@'));
        if source.len() > 500 || !source.is_ascii() || source.contains('\\') || !(local || remote) {
            return Err(invalid(
                "Use an HTTPS URL or a local evidence path of at most 500 characters.",
            ));
        }
        if self.close_at <= t || self.close_at > t + 5 * DAY || self.close_at >= viewer.expires {
            return Err(invalid(
                "Choose a future close within five days and before this paper session expires.",
            ));
        }
        let mut id = [0u8; 12];
        OsRng.try_fill_bytes(&mut id).map_err(|_| {
            Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Could not create the event.",
            )
        })?;
        Ok(Listing {
            id: hex::encode(id),
            title: field(
                &self.title,
                3,
                80,
                "Use 3–80 characters for the event title.",
            )?,
            question: field(
                &self.question,
                8,
                200,
                "Use 8–200 characters for the question.",
            )?,
            rules: field(
                &self.rules,
                12,
                800,
                "Use 12–800 characters for the resolution rules.",
            )?,
            source: source.to_owned(),
            created_at: t,
            close_at: self.close_at,
            creator: viewer.owner.clone(),
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Operation {
    Order(LimitOrder),
    Cancel { order_id: i64 },
    Resolve { result: ResultFixture },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    wallet: Option<crate::tape::Wallet>,
    request_id: String,
    expected_version: Option<i64>,
    #[serde(flatten)]
    operation: Operation,
}
fn digest<T: Serialize>(scope: &str, payload: &T) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(&(scope, payload)).map_err(storage_error)?;
    Ok(Sha256::digest(bytes).to_vec())
}
async fn check_request(
    db: &mut SqliteConnection,
    v: &Viewer,
    id: &str,
    digest: &[u8],
    t: i64,
    releasing: bool,
    market: Option<&str>,
) -> Result<Option<String>, Error> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(Error(
            StatusCode::BAD_REQUEST,
            "Provide a valid unique request ID.",
        ));
    }
    let duplicate: Option<(Vec<u8>, String)> =
        sqlx::query_as("SELECT digest,room FROM community_requests WHERE owner=? AND request_id=?")
            .bind(&v.owner)
            .bind(id)
            .fetch_optional(&mut *db)
            .await?;
    if let Some((previous, room)) = duplicate {
        if digest != previous {
            return Err(Error(
                StatusCode::CONFLICT,
                "This request ID belongs to another action.",
            ));
        }
        return Ok(Some(room));
    }
    let (total, recent): (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(CASE WHEN at>? THEN 1 END) FROM community_requests WHERE owner=?
        AND ((? IS NULL AND room NOT GLOB '7072616374696365*') OR room=?)",
    )
    .bind(t - 60)
    .bind(&v.owner)
    .bind(market)
    .bind(market)
    .fetch_one(&mut *db)
    .await?;
    if !releasing && (total >= 256 || recent >= 60) {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "This community desk has reached its paper action limit.",
        ));
    }
    sqlx::query("INSERT INTO community_wallets(owner,available,reserved,expires) VALUES(?,?,0,?) ON CONFLICT(owner) DO NOTHING")
        .bind(&v.owner).bind(START).bind(v.expires).execute(db).await?;
    Ok(None)
}
async fn record(
    db: &mut SqliteConnection,
    v: &Viewer,
    id: &str,
    room: &str,
    digest: &[u8],
    t: i64,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO community_requests(owner,request_id,room,digest,at) VALUES(?,?,?,?,?)",
    )
    .bind(&v.owner)
    .bind(id)
    .bind(room)
    .bind(digest)
    .bind(t)
    .execute(db)
    .await?;
    Ok(())
}
pub async fn create(
    State(app): State<Shared>,
    h: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    let req: Publish = posted_json(&app, &h, body)?;
    let t = now();
    let v = viewer(&app.db, &h, t).await?;
    let hash = digest("publish", &req)?;
    expire_due(&app.db, t).await?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let t = now();
    if t >= v.expires {
        return Err(store::UNAUTHORIZED);
    }
    let r = if let Some(id) =
        check_request(&mut tx, &v, &req.request_id, &hash, t, false, None).await?
    {
        load(&mut tx, &id).await?
    } else {
        let listing = req.listing(&v, t)?;
        sqlx::query("DELETE FROM community_rooms WHERE settled=1 AND close_at<?")
            .bind(t - 7 * DAY)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM community_wallets WHERE expires<? AND reserved=0")
            .bind(t - 7 * DAY)
            .execute(&mut *tx)
            .await?;
        let (count, own): (i64, i64) = sqlx::query_as(
            "SELECT count(*),count(CASE WHEN creator=? THEN 1 END) FROM community_rooms WHERE creator!='@practice'",
        )
        .bind(&v.owner)
        .fetch_one(&mut *tx)
        .await?;
        if own >= 3 {
            return Err(Error(
                StatusCode::TOO_MANY_REQUESTS,
                "This desk has published its three retained events.",
            ));
        }
        if count >= crate::capacity::current().rooms {
            return Err(Error(StatusCode::TOO_MANY_REQUESTS,"All community event slots are occupied. Settled events leave the catalog seven days after close."));
        }
        let room = Room::new(listing);
        save(&mut tx, &room, Changes::default(), t).await?;
        record(&mut tx, &v, &req.request_id, &room.listing.id, &hash, t).await?;
        room
    };
    let w = wallet(&mut tx, &v.owner).await?;
    tx.commit().await?;
    Ok(Json(r.detail(&v.owner, &w, t)))
}
pub async fn action(
    State(app): State<Shared>,
    Path(id): Path<String>,
    h: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    validate_id(&id)?;
    let req: Request = posted_json(&app, &h, body)?;
    let t = now();
    let v = viewer(&app.db, &h, t).await?;
    let hash = crate::tape::command_digest(digest(&id, &req.operation)?, req.wallet.as_ref())?;
    if id.starts_with("7072616374696365") {
        crate::practice::observe(&app, t).await?;
    }
    expire_due(&app.db, t).await?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let t = now();
    if t >= v.expires {
        return Err(store::UNAUTHORIZED);
    }
    let mut r = load(&mut tx, &id).await?;
    if check_request(
        &mut tx,
        &v,
        &req.request_id,
        &hash,
        t,
        !matches!(req.operation, Operation::Order(_)),
        r.practice.as_ref().map(|_| id.as_str()),
    )
    .await?
    .is_none()
    {
        if req
            .expected_version
            .is_some_and(|version| r.version != version)
        {
            return Err(Error(
                StatusCode::CONFLICT,
                "This event changed. Refresh and review this action again.",
            ));
        }
        let mut changes = Changes::default();
        let order = match &req.operation {
            Operation::Order(order) => Some(*order),
            _ => None,
        };
        let auth =
            crate::tape::authorize(&mut tx, &v.owner, &id, order, req.wallet.as_ref(), t).await?;
        match req.operation {
            Operation::Order(order) => {
                let w = wallet(&mut tx, &v.owner).await?;
                r.trade_authorized(&v.owner, order, &w, t, &mut changes, auth)?;
            }
            Operation::Cancel { order_id } => r.cancel(&v.owner, order_id, &mut changes)?,
            Operation::Resolve { result } => {
                if r.listing.creator != v.owner {
                    return Err(Error(
                        StatusCode::FORBIDDEN,
                        "Only the creator can resolve this event.",
                    ));
                }
                if t < r.listing.close_at {
                    return Err(invalid("The event must close before it can be resolved."));
                }
                r.settle(result, &mut changes)?;
            }
        }
        r.version += 1;
        if let Some(round) = &mut r.practice {
            round.updated_at = t;
        }
        save(&mut tx, &r, changes, t).await?;
        record(&mut tx, &v, &req.request_id, &id, &hash, t).await?;
    }
    let w = wallet(&mut tx, &v.owner).await?;
    tx.commit().await?;
    Ok(Json(r.detail(&v.owner, &w, t)))
}

#[cfg(test)]
mod tests;
