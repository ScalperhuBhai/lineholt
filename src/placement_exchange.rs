use crate::{
    cookie, now, posted_json,
    store::{self, Error},
    Shared,
};
use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{SqliteConnection, SqlitePool};

const DAY: i64 = 86_400;
const MISSING: Error = Error(StatusCode::NOT_FOUND, "This invitation could not be found.");
fn invalid(message: &'static str) -> Error {
    Error(StatusCode::UNPROCESSABLE_ENTITY, message)
}
fn conflict() -> Error {
    Error(
        StatusCode::CONFLICT,
        "The request changed. Refresh and review the current quote.",
    )
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/placements", get(mine).post(create))
        .route("/api/placements/{id}", get(detail))
        .route("/api/placements/{id}/action", post(change))
}
pub async fn init(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS coverage_cases(id TEXT PRIMARY KEY,owner TEXT NOT NULL,created INTEGER NOT NULL,body TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS coverage_owner ON coverage_cases(owner,created);
        CREATE TABLE IF NOT EXISTS coverage_desks(owner TEXT NOT NULL,room TEXT NOT NULL REFERENCES coverage_cases(id) ON DELETE CASCADE,PRIMARY KEY(owner,room));
        CREATE TABLE IF NOT EXISTS coverage_commands(owner TEXT NOT NULL,request_key TEXT NOT NULL,room TEXT NOT NULL REFERENCES coverage_cases(id) ON DELETE CASCADE,digest TEXT NOT NULL,PRIMARY KEY(owner,request_key));").execute(db).await?;
    Ok(())
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Terms {
    area: String,
    limit: i64,
    deductible: i64,
    minutes: i64,
    examples: bool,
}
impl Terms {
    fn validate(&self) -> Result<(), Error> {
        if !matches!(
            self.area.as_str(),
            "Pacific Palisades" | "Altadena" | "Apple Valley"
        ) || !(250_000..=2_000_000).contains(&self.limit)
            || self.limit % 1000 != 0
            || !matches!(self.deductible, 10_000 | 25_000 | 50_000)
            || !matches!(self.minutes, 15 | 60 | 1440)
        {
            return Err(invalid("Choose a listed location, term and deductible. Use a limit of $250,000–$2 million in $1,000 increments."));
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Line {
    owner: String,
    amount: i64,
    bps: i64,
    sequence: i64,
}
#[derive(Serialize, Deserialize)]
struct Case {
    id: String,
    owner: String,
    terms: Terms,
    created: i64,
    closes: i64,
    closed: Option<i64>,
    accepted: Option<i64>,
    version: i64,
    sequence: i64,
    lines: Vec<Line>,
}
impl Case {
    fn phase(&self, t: i64) -> &'static str {
        if self.accepted.is_some() {
            return "accepted";
        }
        let close = self.closed.unwrap_or(self.closes);
        if t < close {
            return "bidding";
        }
        if self.filled() < self.terms.limit {
            return "incomplete";
        }
        if t >= close + DAY {
            return "expired";
        }
        "quoted"
    }
    fn filled(&self) -> i64 {
        self.lines
            .iter()
            .map(|l| l.amount)
            .sum::<i64>()
            .min(self.terms.limit)
    }
    fn place(&mut self, owner: &str, amount: i64, bps: i64) {
        self.sequence += 1;
        self.lines.retain(|l| l.owner != owner);
        self.lines.push(Line {
            owner: owner.to_owned(),
            amount,
            bps,
            sequence: self.sequence,
        });
        self.lines.sort_by_key(|l| (l.bps, l.sequence));
    }
    fn summary(&self, t: i64) -> Value {
        json!({"id":self.id,"area":self.terms.area,"limit":self.terms.limit,"status":self.phase(t),"filled":self.filled(),"closesAt":self.closed.unwrap_or(self.closes)})
    }
    fn view(&self, viewer: &str, t: i64) -> Value {
        let owner = viewer == self.owner;
        let mut remaining = self.terms.limit;
        let mut annual = 0;
        let mut lines = Vec::new();
        for line in &self.lines {
            let accepted = remaining.min(line.amount);
            remaining -= accepted;
            let cost = accepted * line.bps / 100;
            annual += cost;
            if owner || line.owner == viewer || line.owner.starts_with('@') {
                let label = match line.owner.as_str() {
                    "@a" => "Sample desk A".to_owned(),
                    "@b" => "Sample desk B".to_owned(),
                    "@c" => "Sample desk C".to_owned(),
                    _ if line.owner == viewer => "Your desk".to_owned(),
                    _ => format!("Paper desk {}", line.owner[..6].to_ascii_uppercase()),
                };
                lines.push(json!({"label":label,"own":line.owner==viewer,"offered":line.amount,"allocated":accepted,"rateBps":line.bps,"annualCents":cost,"sample":line.owner.starts_with('@')}));
            }
        }
        json!({"id":self.id,"version":self.version,"owner":owner,"terms":self.terms,"status":self.phase(t),"closesAt":self.closed.unwrap_or(self.closes),
            "quoteExpiresAt":self.closed.unwrap_or(self.closes)+DAY,"acceptedAt":self.accepted,"serverTime":t,"lines":lines,"bidCount":self.lines.len(),
            "sampleFinal":self.lines.iter().any(|l|l.owner=="@c"),"filled":self.terms.limit-remaining,"gap":remaining,"annualCents":annual})
    }
    fn act(&mut self, owner: &str, op: &Operation, t: i64) -> Result<(), Error> {
        let phase = self.phase(t);
        match op {
            Operation::Bid { amount, rate_bps } => {
                if self.owner == owner {
                    return Err(invalid(
                        "Open the private desk invitation in a separate tester session.",
                    ));
                }
                if phase != "bidding" {
                    return Err(conflict());
                }
                if !(1000..=self.terms.limit).contains(amount)
                    || amount % 1000 != 0
                    || !(1..=5000).contains(rate_bps)
                {
                    return Err(invalid("Use $1,000 increments within the requested limit and an annual rate of 0.01–50%."));
                }
                if self.lines.len() >= 64 && !self.lines.iter().any(|l| l.owner == owner) {
                    return Err(invalid("This paper request has reached its desk limit."));
                }
                self.place(owner, *amount, *rate_bps);
            }
            Operation::Withdraw => {
                if phase != "bidding" {
                    return Err(conflict());
                }
                let before = self.lines.len();
                self.lines.retain(|l| l.owner != owner);
                if before == self.lines.len() {
                    return Err(invalid("Your desk has no active bid."));
                }
            }
            _ => {
                if owner != self.owner {
                    return Err(Error(
                        StatusCode::FORBIDDEN,
                        "Only the requester can take this action.",
                    ));
                }
                match op {
                    Operation::Example => {
                        if phase != "bidding"
                            || !self.terms.examples
                            || self.lines.iter().any(|l| l.owner == "@c")
                        {
                            return Err(invalid("This sample bid is unavailable."));
                        }
                        let gap = self.terms.limit - self.filled();
                        if gap == 0 {
                            return Err(invalid("This request already has full capacity."));
                        }
                        self.place("@c", gap, 350);
                    }
                    Operation::Close => {
                        if phase != "bidding" {
                            return Err(conflict());
                        }
                        self.closed = Some(t);
                    }
                    Operation::Accept => {
                        if phase != "quoted" {
                            return Err(invalid(
                                "Only a complete, unexpired paper quote can be accepted.",
                            ));
                        }
                        self.accepted = Some(t);
                    }
                    _ => unreachable!(),
                }
            }
        }
        self.version += 1;
        Ok(())
    }
}
async fn viewer(db: &SqlitePool, h: &HeaderMap, t: i64) -> Result<(String, i64), Error> {
    let key = store::key(cookie(h).ok_or(store::UNAUTHORIZED)?);
    let expires: i64 = sqlx::query_scalar("SELECT expires FROM sessions WHERE id=? AND expires>?")
        .bind(&key)
        .bind(t)
        .fetch_optional(db)
        .await?
        .ok_or(store::UNAUTHORIZED)?;
    Ok((hex::encode(key), expires))
}
async fn load(db: &mut SqliteConnection, id: &str) -> Result<Case, Error> {
    if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(MISSING);
    }
    let data: String = sqlx::query_scalar("SELECT body FROM coverage_cases WHERE id=?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(MISSING)?;
    serde_json::from_str(&data).map_err(store::storage_error)
}
async fn save(db: &mut SqliteConnection, c: &Case) -> Result<(), Error> {
    let data = serde_json::to_string(c).map_err(store::storage_error)?;
    sqlx::query("INSERT INTO coverage_cases(id,owner,created,body) VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body")
        .bind(&c.id).bind(&c.owner).bind(c.created).bind(data).execute(db).await?;
    Ok(())
}
fn digest<T: Serialize>(path: &str, req: &T) -> Result<String, Error> {
    Ok(hex::encode(Sha256::digest(
        serde_json::to_vec(&(path, req)).map_err(store::storage_error)?,
    )))
}
async fn prior(
    db: &mut SqliteConnection,
    owner: &str,
    key: &str,
    hash: &str,
) -> Result<Option<String>, Error> {
    if !(12..=80).contains(&key.len())
        || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(invalid("A valid request identifier is required."));
    }
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT room,digest FROM coverage_commands WHERE owner=? AND request_key=?")
            .bind(owner)
            .bind(key)
            .fetch_optional(db)
            .await?;
    match row {
        Some((room, d)) if d == hash => Ok(Some(room)),
        Some(_) => Err(conflict()),
        None => Ok(None),
    }
}
async fn record(
    db: &mut SqliteConnection,
    owner: &str,
    key: &str,
    room: &str,
    hash: &str,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO coverage_commands(owner,request_key,room,digest) VALUES(?,?,?,?)")
        .bind(owner)
        .bind(key)
        .bind(room)
        .bind(hash)
        .execute(db)
        .await?;
    Ok(())
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    request_id: String,
    terms: Terms,
}
async fn create(
    State(app): State<Shared>,
    h: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    let req: Create = posted_json(&app, &h, body)?;
    req.terms.validate()?;
    let (v, expires) = viewer(&app.db, &h, now()).await?;
    let hash = digest("new", &req)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let t = now();
    if t >= expires {
        return Err(store::UNAUTHORIZED);
    }
    if let Some(id) = prior(&mut tx, &v, &req.request_id, &hash).await? {
        return Ok(Json(load(&mut tx, &id).await?.view(&v, t)));
    }
    if t + req.terms.minutes * 60 + DAY >= expires {
        return Err(invalid("This session expires before the quote can be reviewed. Choose a shorter round or start a fresh paper workspace."));
    }
    sqlx::query("DELETE FROM coverage_cases WHERE created<?")
        .bind(t - 14 * DAY)
        .execute(&mut *tx)
        .await?;
    let (total, own): (i64, i64) =
        sqlx::query_as("SELECT count(*),count(CASE WHEN owner=? THEN 1 END) FROM coverage_cases")
            .bind(&v)
            .fetch_one(&mut *tx)
            .await?;
    if own >= 12 || total >= 2400 {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "The paper submission limit has been reached.",
        ));
    }
    let mut random = [0u8; 20];
    OsRng.try_fill_bytes(&mut random).map_err(|_| {
        Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not create a private invitation.",
        )
    })?;
    let mut c = Case {
        id: hex::encode(random),
        owner: v.clone(),
        created: t,
        closes: t + req.terms.minutes * 60,
        terms: req.terms,
        closed: None,
        accepted: None,
        lines: vec![],
        version: 1,
        sequence: 0,
    };
    if c.terms.examples {
        c.place("@a", (c.terms.limit / 5 / 1000) * 1000, 300);
        c.place("@b", (c.terms.limit / 2 / 1000) * 1000, 320);
    }
    save(&mut tx, &c).await?;
    record(&mut tx, &v, &req.request_id, &c.id, &hash).await?;
    tx.commit().await?;
    Ok(Json(c.view(&v, t)))
}
async fn mine(State(app): State<Shared>, h: HeaderMap) -> Result<Json<Value>, Error> {
    let t = now();
    let (v, _) = viewer(&app.db, &h, t).await?;
    let rows:Vec<String>=sqlx::query_scalar("SELECT body FROM coverage_cases WHERE owner=? OR id IN(SELECT room FROM coverage_desks WHERE owner=?) ORDER BY created DESC LIMIT 200").bind(&v).bind(&v).fetch_all(&app.db).await?;
    let mut result = Vec::new();
    for row in rows {
        let c: Case = serde_json::from_str(&row).map_err(store::storage_error)?;
        result.push(c.summary(t));
    }
    Ok(Json(json!({"cases":result})))
}
async fn detail(
    State(app): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, Error> {
    let t = now();
    let (v, _) = viewer(&app.db, &h, t).await?;
    let mut db = app.db.acquire().await?;
    Ok(Json(load(&mut db, &id).await?.view(&v, t)))
}
#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Operation {
    Bid { amount: i64, rate_bps: i64 },
    Withdraw,
    Example,
    Close,
    Accept,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Action {
    request_id: String,
    version: i64,
    operation: Operation,
}
async fn change(
    State(app): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    let req: Action = posted_json(&app, &h, body)?;
    let (v, expires) = viewer(&app.db, &h, now()).await?;
    let hash = digest(&id, &req)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let t = now();
    if t >= expires {
        return Err(store::UNAUTHORIZED);
    }
    let mut c = load(&mut tx, &id).await?;
    if prior(&mut tx, &v, &req.request_id, &hash).await?.is_none() {
        if req.version != c.version {
            return Err(conflict());
        }
        if c.version > 1200 && matches!(req.operation, Operation::Bid { .. }) {
            return Err(invalid("This auction's paper bid capacity is exhausted."));
        }
        c.act(&v, &req.operation, t)?;
        if matches!(req.operation, Operation::Bid { .. }) {
            sqlx::query("INSERT OR IGNORE INTO coverage_desks(owner,room) VALUES(?,?)")
                .bind(&v)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
        save(&mut tx, &c).await?;
        record(&mut tx, &v, &req.request_id, &id, &hash).await?;
    }
    tx.commit().await?;
    Ok(Json(c.view(&v, t)))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn empty_case() -> Case {
        Case {
            id: "id".into(),
            owner: "owner".into(),
            terms: Terms {
                area: "Pacific Palisades".into(),
                limit: 1_000_000,
                deductible: 25_000,
                minutes: 60,
                examples: true,
            },
            created: 1,
            closes: 3601,
            closed: None,
            accepted: None,
            version: 1,
            sequence: 0,
            lines: vec![],
        }
    }
    #[test]
    fn competition_changes_the_price_and_locks_the_accepted_quote() {
        let mut c = empty_case();
        c.place("@a", 200_000, 300);
        c.place("@b", 500_000, 320);
        c.act(
            "deskone",
            &Operation::Bid {
                amount: 400_000,
                rate_bps: 350,
            },
            10,
        )
        .unwrap();
        assert_eq!(c.view("owner", 11)["annualCents"], 3_250_000);
        c.act(
            "desktwo",
            &Operation::Bid {
                amount: 400_000,
                rate_bps: 290,
            },
            12,
        )
        .unwrap();
        assert_eq!(c.view("owner", 13)["annualCents"], 3_040_000);
        assert_eq!(c.view("deskone", 13)["lines"].as_array().unwrap().len(), 3);
        assert!(c.act("deskone", &Operation::Close, 14).is_err());
        c.act("owner", &Operation::Close, 15).unwrap();
        assert!(c.act("desktwo", &Operation::Withdraw, 16).is_err());
        c.act("owner", &Operation::Accept, 17).unwrap();
        assert_eq!(c.phase(100000), "accepted");
    }

    fn bid(amount: i64, rate_bps: i64) -> Operation {
        Operation::Bid { amount, rate_bps }
    }

    #[test]
    fn lowest_rate_then_fifo_allocates_the_margin_and_withdrawal_restores_the_next_line() {
        let mut c = empty_case();
        let allocation =
            |c: &Case, desk: &str| c.view(desk, 20)["lines"][0]["allocated"].as_i64().unwrap();
        c.act("desk_first", &bid(700_000, 300), 5).unwrap();
        c.act("desk_second", &bid(700_000, 300), 5).unwrap();
        assert_eq!(allocation(&c, "desk_first"), 700_000);
        assert_eq!(allocation(&c, "desk_second"), 300_000);
        c.act("desk_first", &bid(650_000, 300), 6).unwrap();
        assert_eq!(allocation(&c, "desk_second"), 700_000);
        assert_eq!(allocation(&c, "desk_first"), 300_000);
        c.act("desk_third", &bid(400_000, 275), 7).unwrap();
        assert_eq!(allocation(&c, "desk_third"), 400_000);
        assert_eq!(allocation(&c, "desk_second"), 600_000);
        assert_eq!(allocation(&c, "desk_first"), 0);
        assert_eq!(c.view("owner", 8)["annualCents"], 2_900_000);
        c.act("desk_third", &Operation::Withdraw, 9).unwrap();
        assert_eq!(allocation(&c, "desk_second"), 700_000);
        assert_eq!(allocation(&c, "desk_first"), 300_000);
        assert_eq!(c.view("owner", 10)["annualCents"], 3_000_000);
        c.act("desk_second", &Operation::Withdraw, 11).unwrap();
        assert_eq!(c.view("owner", 12)["gap"], 350_000);
        assert_eq!(c.view("owner", 12)["annualCents"], 1_950_000);
    }

    #[test]
    fn bidding_and_acceptance_obey_exact_expiry_for_scheduled_or_early_close() {
        for early in [false, true] {
            let mut c = empty_case();
            let closing = if early { 91 } else { c.closes };
            c.act("desk_first", &bid(1_000_000, 331), closing - 1)
                .unwrap();
            assert_eq!(c.phase(closing - 1), "bidding");
            assert!(c.act("owner", &Operation::Accept, closing - 1).is_err());
            if early {
                c.act("owner", &Operation::Close, closing).unwrap();
            }
            assert_eq!(c.phase(closing), "quoted");
            assert!(c.act("desk_first", &Operation::Withdraw, closing).is_err());
            assert!(c.act("desk_other", &bid(1_000_000, 250), closing).is_err());
            let deadline = closing + DAY;
            assert_eq!(c.view("owner", closing)["quoteExpiresAt"], deadline);
            assert_eq!(c.phase(deadline - 1), "quoted");
            assert_eq!(c.phase(deadline), "expired");
            assert!(c.act("owner", &Operation::Accept, deadline).is_err());
            assert!(c.accepted.is_none());
            c.act("owner", &Operation::Accept, deadline - 1).unwrap();
            assert_eq!(c.phase(deadline + DAY), "accepted");
            assert_eq!(c.view("owner", deadline + DAY)["annualCents"], 3_310_000);
        }
        let mut short = empty_case();
        short.act("desk_first", &bid(999_000, 200), 5).unwrap();
        assert_eq!(short.phase(short.closes), "incomplete");
        assert!(short
            .act("owner", &Operation::Accept, short.closes)
            .is_err());
    }

    #[test]
    fn requester_and_invited_desks_have_separate_controls_and_private_lines() {
        let mut c = empty_case();
        c.act("desk_first", &bid(600_000, 305), 5).unwrap();
        c.act("desk_other", &bid(500_000, 315), 6).unwrap();
        let before = serde_json::to_value(&c).unwrap();
        for op in [Operation::Close, Operation::Accept, Operation::Example] {
            assert_eq!(
                c.act("desk_first", &op, 7).unwrap_err().0,
                StatusCode::FORBIDDEN
            );
        }
        assert!(c.act("owner", &bid(500_000, 100), 8).is_err());
        assert!(c.act("owner", &Operation::Withdraw, 8).is_err());
        assert!(c.act("third-desk", &Operation::Withdraw, 8).is_err());
        assert_eq!(serde_json::to_value(&c).unwrap(), before);
        let first = c.view("desk_first", 9);
        assert_eq!(first["owner"], false);
        assert_eq!(first["lines"].as_array().unwrap().len(), 1);
        assert_eq!(first["lines"][0]["label"], "Your desk");
        assert_eq!(first["lines"][0]["allocated"], 600_000);
        assert_eq!(c.view("third-desk", 9)["lines"], json!([]));
        assert_eq!(c.view("owner", 9)["lines"].as_array().unwrap().len(), 2);
        c.act("owner", &Operation::Close, 10).unwrap();
        assert_eq!(
            c.act("desk_first", &Operation::Accept, 11).unwrap_err().0,
            StatusCode::FORBIDDEN
        );
        c.act("owner", &Operation::Accept, 11).unwrap();
    }

    #[tokio::test]
    async fn bids_waiting_for_the_writer_recheck_both_the_market_and_session_deadline() {
        use std::{collections::HashMap, sync::Arc, time::Duration};
        let path = crate::tests::DatabaseFile::new();
        let db = store::open(&path).await.unwrap();
        init(&db).await.unwrap();
        let service = Arc::new(crate::App {
            db: db.clone(),
            cookie_path: "/",
            practice_slot: Default::default(),
            origin: "http://localhost:8080".into(),
            assets: HashMap::new(),
        });
        let mut clients = Vec::new();
        for _ in 0..2 {
            let token = store::resume(&db, None, now()).await.unwrap().1.unwrap();
            let mut headers = HeaderMap::new();
            headers.insert("origin", service.origin.parse().unwrap());
            headers.insert("content-type", "application/json".parse().unwrap());
            headers.insert(
                "cookie",
                format!("{}={token}", crate::COOKIE).parse().unwrap(),
            );
            clients.push((token, headers));
        }
        let mut c = empty_case();
        c.id = "a".repeat(40);
        let deadline = now() + 2;
        c.closes = deadline;
        let mut seed = db.begin().await.unwrap();
        save(&mut seed, &c).await.unwrap();
        sqlx::query("UPDATE sessions SET expires=? WHERE id=?")
            .bind(deadline)
            .bind(store::key(&clients[1].0))
            .execute(&mut *seed)
            .await
            .unwrap();
        seed.commit().await.unwrap();
        let lock = db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let command = || {
            Ok(Bytes::from(
                json!({"requestId":"queue-test-command","version":1,
            "operation":{"type":"bid","amount":100_000,"rateBps":300}})
                .to_string(),
            ))
        };
        let pending = |headers: HeaderMap| {
            change(
                State(service.clone()),
                headers,
                Path(c.id.clone()),
                command(),
            )
        };
        let release = async {
            tokio::time::sleep(Duration::from_millis(2100)).await;
            lock.commit().await.unwrap();
        };
        let (closed, expired, ()) = tokio::join!(
            pending(clients[0].1.clone()),
            pending(clients[1].1.clone()),
            release
        );
        assert_eq!(closed.unwrap_err().0, StatusCode::CONFLICT);
        assert_eq!(expired.unwrap_err().0, StatusCode::UNAUTHORIZED);
        let mut connection = db.acquire().await.unwrap();
        let after = load(&mut connection, &c.id).await.unwrap();
        assert_eq!(after.version, 1);
        assert!(after.lines.is_empty());
        drop(connection);
        db.close().await;
    }
}
