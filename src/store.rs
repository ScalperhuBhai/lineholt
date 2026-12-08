use crate::engine::{Action, Terminal};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use std::path::Path;
use std::time::Duration;

pub const SESSION_SECONDS: i64 = 7 * 24 * 60 * 60;
const MAX_REQUESTS: i64 = 256;
const MAX_ACTIONS_PER_MINUTE: i64 = 60;

#[derive(Debug)]
pub struct Error(pub StatusCode, pub &'static str);
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({"error": self.1}))).into_response()
    }
}
impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        eprintln!("Paper database error: {e}");
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            "Paper session storage is temporarily unavailable.",
        )
    }
}
pub const UNAUTHORIZED: Error = Error(
    StatusCode::UNAUTHORIZED,
    "Start or resume your paper session.",
);
pub(crate) fn storage_error(e: serde_json::Error) -> Error {
    eprintln!("Paper state format error: {e}");
    Error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not read the saved paper workspace.",
    )
}

pub async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(4))
        .pragma("journal_size_limit", "8388608");
    let bytes = i64::from(crate::capacity::current().database_pages) * 4096;
    let db = SqlitePoolOptions::new()
        .max_connections(3)
        .after_connect(move |conn, _| {
            Box::pin(async move {
                let size: i64 = sqlx::query_scalar("PRAGMA page_size")
                    .fetch_one(&mut *conn)
                    .await?;
                let max = bytes / size;
                let installed: i64 = sqlx::query_scalar(&format!("PRAGMA max_page_count={max}"))
                    .fetch_one(conn)
                    .await?;
                if installed != max {
                    return Err(sqlx::Error::Protocol(
                        "Existing database exceeds its configured storage limit".into(),
                    ));
                }
                Ok(())
            })
        })
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(options)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS sessions(
        id BLOB PRIMARY KEY, created INTEGER NOT NULL, expires INTEGER NOT NULL, state TEXT NOT NULL
      ) WITHOUT ROWID;
      CREATE INDEX IF NOT EXISTS sessions_created ON sessions(created);
      CREATE INDEX IF NOT EXISTS sessions_expire ON sessions(expires);
      CREATE TABLE IF NOT EXISTS actions(
        session_id BLOB NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        request_id TEXT NOT NULL, digest BLOB NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY(session_id, request_id)
      ) WITHOUT ROWID;",
    )
    .execute(&db)
    .await?;
    crate::tape::init(&db).await?;
    crate::community::init(&db).await?;
    crate::practice::init(&db).await?;
    Ok(db)
}

pub(crate) fn key(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}
pub fn valid_token(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub async fn read(db: &SqlitePool, token: &str, now: i64) -> Result<Terminal, Error> {
    let saved: Option<String> =
        sqlx::query_scalar("SELECT state FROM sessions WHERE id=? AND expires>?")
            .bind(key(token))
            .bind(now)
            .fetch_optional(db)
            .await?;
    serde_json::from_str(&saved.ok_or(UNAUTHORIZED)?).map_err(storage_error)
}

pub async fn resume(
    db: &SqlitePool,
    token: Option<&str>,
    now: i64,
) -> Result<(Terminal, Option<String>), Error> {
    if let Some(t) = token {
        match read(db, t, now).await {
            Ok(state) => return Ok((state, None)),
            Err(Error(StatusCode::UNAUTHORIZED, _)) => {}
            Err(e) => return Err(e),
        }
    }
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM sessions WHERE expires<=?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let (count, recent): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM sessions), (SELECT count(*) FROM sessions WHERE created>?)",
    )
    .bind(now - 60)
    .fetch_one(&mut *tx)
    .await?;
    let capacity = crate::capacity::current();
    if count >= capacity.sessions || recent >= capacity.starts_per_minute {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "The paper demo is at capacity. Please return later.",
        ));
    }
    let mut entropy = [0u8; 32];
    OsRng.try_fill_bytes(&mut entropy).map_err(|_| {
        Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not start a secure paper session.",
        )
    })?;
    let token = hex::encode(entropy);
    let state = Terminal::new();
    sqlx::query("INSERT INTO sessions(id,created,expires,state) VALUES(?,?,?,?)")
        .bind(key(&token))
        .bind(now)
        .bind(now + SESSION_SECONDS)
        .bind(serde_json::to_string(&state).map_err(storage_error)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((state, Some(token)))
}

#[derive(Clone, Copy)]
pub enum BookKind {
    Mesa,
    Featured,
}
impl BookKind {
    pub fn select(self) -> &'static str {
        match self {
            Self::Mesa => "SELECT state FROM sessions WHERE id=? AND expires>?",
            Self::Featured => {
                "SELECT coalesce(f.state,t.state) FROM sessions s
                JOIN featured_template t ON t.id='la-wildfire'
                LEFT JOIN featured_accounts f ON f.session_id=s.id WHERE s.id=? AND s.expires>?"
            }
        }
    }
    fn update(self) -> &'static str {
        match self {
            Self::Mesa => "UPDATE sessions SET state=? WHERE id=?",
            Self::Featured => {
                "INSERT INTO featured_accounts(state,session_id) VALUES(?,?)
                ON CONFLICT(session_id) DO UPDATE SET state=excluded.state"
            }
        }
    }
}
#[cfg(test)]
pub async fn apply(
    db: &SqlitePool,
    token: &str,
    request_id: &str,
    action: &Action,
    expected_version: Option<i64>,
    now: i64,
) -> Result<Terminal, Error> {
    apply_to(
        db,
        BookKind::Mesa,
        token,
        request_id,
        action,
        expected_version,
        now,
    )
    .await
}
#[cfg(test)]
pub async fn apply_to(
    db: &SqlitePool,
    book: BookKind,
    token: &str,
    request_id: &str,
    action: &Action,
    expected_version: Option<i64>,
    now: i64,
) -> Result<Terminal, Error> {
    let command = crate::Command {
        request_id: request_id.into(),
        action: action.clone(),
        expected_version,
        wallet: None,
    };
    apply_signed(db, book, token, &command, now).await
}
pub async fn apply_signed(
    db: &SqlitePool,
    book: BookKind,
    token: &str,
    command: &crate::Command,
    now: i64,
) -> Result<Terminal, Error> {
    let request_id = command.request_id.as_str();
    let action = &command.action;
    let expected_version = command.expected_version;
    let wallet = command.wallet.as_ref();
    let clock = std::time::Instant::now();
    if request_id.is_empty()
        || request_id.len() > 80
        || !request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error(
            StatusCode::BAD_REQUEST,
            "Provide a valid unique request ID.",
        ));
    }
    let id = key(token);
    let scope = match book {
        BookKind::Mesa => "mesa",
        BookKind::Featured => "featured",
    };
    let digest =
        Sha256::digest(serde_json::to_vec(&(scope, action)).map_err(storage_error)?).to_vec();
    let digest = crate::tape::command_digest(digest, wallet)?;
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let now = now + clock.elapsed().as_secs() as i64;
    let saved: Option<String> = sqlx::query_scalar(book.select())
        .bind(&id)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
    let mut state: Terminal =
        serde_json::from_str(&saved.ok_or(UNAUTHORIZED)?).map_err(storage_error)?;
    let previous: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT digest FROM actions WHERE session_id=? AND request_id=?")
            .bind(&id)
            .bind(request_id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(d) = previous {
        // Earlier private installations stored the unscoped Mesa request digest.
        // Accept it only for an identical unsigned Mesa retry.
        let legacy = matches!(book, BookKind::Mesa)
            && wallet.is_none()
            && d != digest
            && d[..] == Sha256::digest(serde_json::to_vec(action).map_err(storage_error)?)[..];
        if d != digest && !legacy {
            return Err(Error(
                StatusCode::CONFLICT,
                "That request ID already belongs to another action.",
            ));
        }
        tx.commit().await?;
        return Ok(state);
    }
    if expected_version.is_some_and(|v| v != state.version) {
        return Err(Error(
            StatusCode::CONFLICT,
            "Your paper workspace has changed. Refresh it and review this action again.",
        ));
    }
    let (count, recent): (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(CASE WHEN at>? THEN 1 END) FROM actions WHERE session_id=?",
    )
    .bind(now - 60)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_REQUESTS {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "This workspace reached its weekly paper action limit.",
        ));
    }
    if recent >= MAX_ACTIONS_PER_MINUTE {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Please wait a minute before another paper action.",
        ));
    }

    let owner = hex::encode(&id);
    let order = match *action {
        Action::Order {
            side,
            outcome,
            price,
            quantity,
        } => Some(crate::community_book::LimitOrder {
            side,
            outcome,
            price,
            quantity,
        }),
        _ => None,
    };
    let auth = crate::tape::authorize(&mut tx, &owner, scope, order, wallet, now).await?;
    state
        .apply_authorized(action, now, auth)
        .map_err(|msg| Error(StatusCode::UNPROCESSABLE_ENTITY, msg))?;
    crate::tape::append(&mut tx, scope, Some(&owner), &state.matches, now).await?;
    state.matches.clear();
    sqlx::query(book.update())
        .bind(serde_json::to_string(&state).map_err(storage_error)?)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO actions(session_id,request_id,digest,at) VALUES(?,?,?,?)")
        .bind(&id)
        .bind(request_id)
        .bind(digest)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(state)
}
