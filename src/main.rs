mod assets;
mod capacity;
mod community;
mod community_book;
mod engine;
mod featured;
mod placement_exchange;
mod practice;
mod store;
mod tape;

use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, DefaultBodyLimit, OriginalUri, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use engine::{Action, Terminal};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    env,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use store::Error;

const COOKIE: &str = "lineholt_session";
struct App {
    db: SqlitePool,
    origin: String,
    cookie_path: &'static str,
    practice_slot: tokio::sync::Mutex<Option<i64>>,
    assets: assets::Assets,
}
type Shared = Arc<App>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_secs() as i64
}

fn cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find_map(|(k, v)| (k == COOKIE && store::valid_token(v)).then_some(v))
}
fn posted_json<T: for<'de> Deserialize<'de>>(
    app: &App,
    h: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<T, Error> {
    if h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(&app.origin) {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "This action must start from the Lineholt terminal.",
        ));
    }
    let content = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next());
    if !content.is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json")) {
        return Err(Error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Use a JSON request.",
        ));
    }
    let bytes = body.map_err(|e| Error(e.status(), "The action body could not be accepted."))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| Error(StatusCode::BAD_REQUEST, "Invalid paper action or input."))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Command {
    wallet: Option<tape::Wallet>,
    request_id: String,
    expected_version: Option<i64>,
    #[serde(flatten)]
    action: Action,
}

async fn session(
    State(app): State<Shared>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Error> {
    let _: Empty = posted_json(&app, &headers, body)?;
    let (state, fresh) = store::resume(&app.db, cookie(&headers), now()).await?;
    let mut r = Json(state).into_response();
    if let Some(token) = fresh {
        let secure = if app.origin.starts_with("https://") {
            "; Secure"
        } else {
            ""
        };
        let value = format!(
            "{COOKIE}={token}; Path={}; Max-Age={}; HttpOnly; SameSite=Strict{secure}",
            app.cookie_path,
            store::SESSION_SECONDS
        );
        r.headers_mut().insert(
            header::SET_COOKIE,
            HeaderValue::from_str(&value).expect("hex cookie"),
        );
    }
    Ok(r)
}
async fn state(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Terminal>, Error> {
    Ok(Json(
        store::read(&app.db, cookie(&headers).ok_or(store::UNAUTHORIZED)?, now()).await?,
    ))
}
async fn action(
    State(app): State<Shared>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Terminal>, Error> {
    let req: Command = posted_json(&app, &headers, body)?;
    Ok(Json(
        store::apply_signed(
            &app.db,
            store::BookKind::Mesa,
            cookie(&headers).ok_or(store::UNAUTHORIZED)?,
            &req,
            now(),
        )
        .await?,
    ))
}
async fn health(State(app): State<Shared>) -> Result<Json<serde_json::Value>, Error> {
    sqlx::query("SELECT 1").execute(&app.db).await?;
    Ok(Json(serde_json::json!({"ok":true})))
}
async fn web(State(app): State<Shared>, OriginalUri(uri): OriginalUri, h: HeaderMap) -> Response {
    let path = uri.path();
    if path == "/placement" {
        return Redirect::permanent("placement/").into_response();
    }
    if matches!(path, "/terminal" | "/explorer") {
        // A relative location retains any mount prefix set by the public proxy.
        let directory = path.trim_start_matches('/');
        let location = match uri.query() {
            Some(query) => format!("{directory}/?{query}"),
            None => format!("{directory}/"),
        };
        return Redirect::permanent(&location).into_response();
    }
    let asset = if path == "/placement/" {
        "/placement/index.html"
    } else if path == "/explorer/" {
        "/explorer/index.html"
    } else if path == "/" && app.assets.contains_key("/welcome.html") {
        "/welcome.html"
    } else if let Some(relative) = path.strip_prefix("/terminal/") {
        return assets::serve(&app.assets, &format!("/{relative}"), &h);
    } else {
        path
    };
    assets::serve(&app.assets, asset, &h)
}
async fn defaults(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    response
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    capacity::configure()?;
    let port: u16 = env::var("LINEHOLT_PORT")
        .unwrap_or_else(|_| "8080".into())
        .parse()?;
    let address = match env::var("LINEHOLT_BIND").as_deref() {
        Ok("container") => Ipv4Addr::UNSPECIFIED,
        Ok("local") | Err(_) => Ipv4Addr::LOCALHOST,
        Ok(_) => return Err("Use local or container for LINEHOLT_BIND".into()),
    };
    let bind = SocketAddr::from((address, port));
    let origin = env::var("LINEHOLT_ORIGIN").unwrap_or_else(|_| format!("http://localhost:{port}"));
    let uri: axum::http::Uri = origin.parse()?;
    if !matches!(uri.scheme_str(), Some("https" | "http"))
        || uri.authority().is_none()
        || uri.query().is_some()
        || origin.ends_with('/')
        || uri.path() != "/"
    {
        return Err(
            "LINEHOLT_ORIGIN must be a complete HTTP(S) origin without a trailing slash".into(),
        );
    }
    let path =
        PathBuf::from(env::var_os("LINEHOLT_DB").unwrap_or_else(|| "data/lineholt.sqlite3".into()));
    let directory = PathBuf::from(env::var_os("LINEHOLT_WEB_DIR").unwrap_or_else(|| "web".into()));
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let cookie_path = match env::var("LINEHOLT_COOKIE_PATH").as_deref() {
        Ok("/") | Err(env::VarError::NotPresent) => "/",
        Ok("/lineholt") => "/lineholt",
        _ => return Err("LINEHOLT_COOKIE_PATH must be / or /lineholt".into()),
    };
    let app = Arc::new(App {
        db: store::open(&path).await?,
        origin,
        cookie_path,
        practice_slot: Default::default(),
        assets: assets::load(&directory)?,
    });
    tape::configure_live(
        &app.db,
        env::var("LINEHOLT_TAPE_CHAIN_ID").ok(),
        env::var("LINEHOLT_TAPE_CONTRACT").ok(),
    )
    .await
    .map_err(|e| e.1)?;
    let schedule = practice::Schedule::parse(
        env::var("LINEHOLT_PRACTICE_CADENCE").ok().as_deref(),
        env::var("LINEHOLT_PRACTICE_BURST").ok().as_deref(),
    )?;
    placement_exchange::init(&app.db).await?;
    featured::seed(&app.db).await.map_err(|e| e.1)?;
    let runner = app.db.clone();
    tokio::spawn(async move {
        let mut cadence = tokio::time::interval(std::time::Duration::from_secs(60));
        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            cadence.tick().await;
            if let Err(error) = practice::settle_due(&runner, now()).await {
                eprintln!("Practice round settlement: {}", error.1);
            }
        }
    });
    if let Some(schedule) = schedule {
        eprintln!(
            "Automated practice desk: {} tick(s) every {} s",
            schedule.burst, schedule.every
        );
        tokio::spawn(practice::drive(app.db.clone(), schedule));
    }
    let endpoints = Router::new()
        .merge(placement_exchange::routes())
        .route("/api/tape", get(tape::list))
        .route("/api/tape/{id}", get(tape::detail))
        .route("/api/wallet/prepare", post(tape::prepare))
        .route("/healthz", get(health))
        .route("/api/session", post(session))
        .route("/api/featured", get(featured::state))
        .route("/api/featured/action", post(featured::action))
        .route("/api/featured/rules", get(featured::rules))
        .route("/api/state", get(state))
        .route("/api/action", post(action))
        .route(
            "/api/events",
            get(community::catalog).post(community::create),
        )
        .route("/api/practice", get(practice::feed))
        .route("/api/events/{id}", get(community::get_room))
        .route("/api/events/{id}/action", post(community::action));
    let router = Router::new()
        .merge(endpoints.clone())
        .nest("/terminal", endpoints)
        .fallback(get(web))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn(defaults))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!(
        "Lineholt paper terminal listening on {}",
        listener.local_addr()?
    );
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM");
            tokio::select! { _=term.recv()=>(), _=tokio::signal::ctrl_c()=>() }
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
