mod crypto;
mod read;
#[cfg(test)]
mod tests;
use crate::community_book::LimitOrder;
use crate::engine::{Outcome, Side};
use crate::store::Error;
use crate::{cookie, now, posted_json, store, Shared};
use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use crypto::*;
pub use crypto::{Authorization, Wallet};
use rand::{rngs::OsRng, RngCore};
pub use read::{detail, list};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};

const BAD: Error = Error(
    StatusCode::UNPROCESSABLE_ENTITY,
    "Invalid wallet authorization, market, or order.",
);
const DOMAIN: Error = Error(
    StatusCode::SERVICE_UNAVAILABLE,
    "Wallet signing requires a configured test chain and trade tape.",
);
pub async fn init(db: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS tape_secret(id INTEGER PRIMARY KEY CHECK(id=1),salt BLOB NOT NULL);
      INSERT OR IGNORE INTO tape_secret VALUES(1,randomblob(32));
      CREATE TABLE IF NOT EXISTS tape_config(id INTEGER PRIMARY KEY CHECK(id=1),chain_id INTEGER,contract TEXT,status TEXT NOT NULL DEFAULT 'offline',heartbeat_at INTEGER NOT NULL DEFAULT 0);
      INSERT INTO tape_config(id) SELECT 1 WHERE NOT EXISTS(SELECT 1 FROM tape_config);
      CREATE TRIGGER IF NOT EXISTS tape_domain_update BEFORE UPDATE ON tape_config
      WHEN OLD.chain_id IS NOT NULL AND (NEW.chain_id IS NOT OLD.chain_id OR NEW.contract IS NOT OLD.contract)
      BEGIN SELECT RAISE(ABORT,'The configured trade tape domain is immutable'); END;
      CREATE TRIGGER IF NOT EXISTS tape_domain_insert BEFORE INSERT ON tape_config
      WHEN EXISTS(SELECT 1 FROM tape_config WHERE chain_id IS NOT NULL AND (chain_id IS NOT NEW.chain_id OR contract IS NOT NEW.contract))
      BEGIN SELECT RAISE(ABORT,'The configured trade tape domain is immutable'); END;
      CREATE TRIGGER IF NOT EXISTS tape_domain_delete BEFORE DELETE ON tape_config WHEN OLD.chain_id IS NOT NULL
      BEGIN SELECT RAISE(ABORT,'The configured trade tape domain is immutable'); END;
      CREATE TABLE IF NOT EXISTS tape_fills(market_id TEXT NOT NULL,seq INTEGER NOT NULL CHECK(seq>=1),
        fill_id TEXT NOT NULL UNIQUE,outcome INTEGER NOT NULL,side INTEGER NOT NULL,price INTEGER NOT NULL,
        shares INTEGER NOT NULL,maker_tag TEXT NOT NULL,taker_tag TEXT NOT NULL,signer TEXT NOT NULL,
        order_digest TEXT NOT NULL,created_at INTEGER NOT NULL,market TEXT NOT NULL,source TEXT NOT NULL,
        maker_auth TEXT,taker_auth TEXT,chain_id INTEGER NOT NULL,contract TEXT NOT NULL,PRIMARY KEY(chain_id,contract,market_id,seq)) WITHOUT ROWID;
      CREATE INDEX IF NOT EXISTS tape_recent ON tape_fills(created_at DESC,market_id,seq DESC);
      CREATE INDEX IF NOT EXISTS tape_maker ON tape_fills(maker_tag,created_at DESC);
      CREATE INDEX IF NOT EXISTS tape_taker ON tape_fills(taker_tag,created_at DESC);
      CREATE TABLE IF NOT EXISTS tape_batches(market_id TEXT NOT NULL,first_seq INTEGER NOT NULL,last_seq INTEGER NOT NULL,
        tx_hash TEXT NOT NULL,block_number INTEGER NOT NULL,root TEXT NOT NULL,chain_id INTEGER NOT NULL,
        contract TEXT NOT NULL, PRIMARY KEY(chain_id,contract,market_id,first_seq)) WITHOUT ROWID;
      CREATE TABLE IF NOT EXISTS tape_nonces(signer TEXT NOT NULL,nonce TEXT NOT NULL,PRIMARY KEY(signer,nonce)) WITHOUT ROWID;")
        .execute(db).await?;
    // Preserve a database first opened by a worker without health heartbeats.
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('tape_config') WHERE name='heartbeat_at')",
    )
    .fetch_one(db)
    .await?;
    if !present {
        sqlx::query("ALTER TABLE tape_config ADD COLUMN heartbeat_at INTEGER NOT NULL DEFAULT 0")
            .execute(db)
            .await?;
    }
    Ok(())
}

/// An operator can pin the expected public test deployment before the recorder starts.
pub async fn configure_live(
    db: &SqlitePool,
    chain: Option<String>,
    contract: Option<String>,
) -> Result<(), Error> {
    let (chain, expected) = match (chain, contract) {
        (None, None) => return Ok(()),
        (Some(chain), Some(addr)) if chain == "421614" => (
            421614_i64,
            hexword(
                decode::<20>(&addr)
                    .filter(|v| *v != [0; 20])
                    .ok_or(DOMAIN)?,
            ),
        ),
        _ => return Err(DOMAIN),
    };
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let (previous, address): (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT chain_id,contract FROM tape_config WHERE id=1")
            .fetch_one(&mut *tx)
            .await?;
    match (previous, address) {
        (None, None) => {
            sqlx::query("UPDATE tape_config SET chain_id=?,contract=?,status='offline',heartbeat_at=0 WHERE id=1")
            .bind(chain).bind(&expected).execute(&mut *tx).await?;
        }
        (Some(id), Some(addr)) if id == chain && addr == expected => {}
        _ => {
            return Err(Error(
                StatusCode::CONFLICT,
                "Configured public test tape differs from this database.",
            ))
        }
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Matched {
    pub outcome: Outcome,
    pub side: Side,
    pub price: i64,
    pub shares: i64,
    pub maker: String,
    pub taker: String,
    pub maker_auth: Option<Authorization>,
    pub taker_auth: Option<Authorization>,
}
fn tag(salt: &[u8], owner: &str) -> String {
    hexword(hash(
        [b"lineholt:actor:v1:".as_slice(), salt, owner.as_bytes()].concat(),
    ))
}
fn market_ok(market: &str) -> bool {
    matches!(market, "mesa" | "featured")
        || (market.len() == 24
            && market
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
}
async fn salt(c: &mut SqliteConnection) -> Result<Vec<u8>, Error> {
    Ok(
        sqlx::query_scalar("SELECT salt FROM tape_secret WHERE id=1")
            .fetch_one(c)
            .await?,
    )
}
async fn owner(c: &mut SqliteConnection, h: &HeaderMap) -> Result<String, Error> {
    let key = store::key(cookie(h).ok_or(store::UNAUTHORIZED)?);
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions WHERE id=? AND expires>?)")
            .bind(&key)
            .bind(now())
            .fetch_one(c)
            .await?;
    if !exists {
        return Err(store::UNAUTHORIZED);
    }
    Ok(hex::encode(key))
}
async fn domain(c: &mut SqliteConnection) -> Result<(u64, [u8; 20]), Error> {
    let (chain, contract, status, heartbeat): (Option<i64>, Option<String>, String, i64) =
        sqlx::query_as("SELECT chain_id,contract,status,heartbeat_at FROM tape_config WHERE id=1")
            .fetch_one(c)
            .await?;
    if status != "ready" || !fresh_heartbeat(heartbeat) {
        return Err(DOMAIN);
    }
    match (chain, contract.as_deref().and_then(decode::<20>)) {
        (Some(id @ (421614 | 31337)), Some(addr)) if addr != [0; 20] => Ok((id as u64, addr)),
        _ => Err(DOMAIN),
    }
}
fn fresh_heartbeat(at: i64) -> bool {
    (now() - 120..=now() + 10).contains(&at)
}
fn nonce_prefix(salt: &[u8], owner: &str, market: Word, addr: [u8; 20]) -> [u8; 16] {
    hash(
        [
            b"lineholt:session-order:v1:".as_slice(),
            salt,
            owner.as_bytes(),
            &market,
            &addr,
        ]
        .concat(),
    )[..16]
        .try_into()
        .expect("prefix")
}
fn check_limits(order: LimitOrder) -> Result<(), Error> {
    if !(1..=99).contains(&order.price) || !(1..=10_000).contains(&order.quantity) {
        Err(BAD)
    } else {
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    market: String,
    signer: String,
    side: Side,
    outcome: Outcome,
    price: i64,
    quantity: i64,
}
pub async fn prepare(
    State(app): State<Shared>,
    h: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    let r: Prepare = posted_json(&app, &h, body)?;
    let addr = decode::<20>(&r.signer)
        .filter(|s| *s != [0; 20])
        .ok_or(BAD)?;
    if !market_ok(&r.market) {
        return Err(BAD);
    }
    let order = LimitOrder {
        side: r.side,
        outcome: r.outcome,
        price: r.price,
        quantity: r.quantity,
    };
    check_limits(order)?;
    let mut c = app.db.acquire().await?;
    let user = owner(&mut c, &h).await?;
    if !matches!(r.market.as_str(), "mesa" | "featured") {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM community_rooms WHERE id=? AND settled=0 AND close_at>?)",
        )
        .bind(&r.market)
        .bind(now())
        .fetch_one(&mut *c)
        .await?;
        if !exists {
            return Err(BAD);
        }
    }
    let (chain, contract) = domain(&mut c).await?;
    let market = market_id(&r.market);
    let mut nonce = [0; 32];
    nonce[..16].copy_from_slice(&nonce_prefix(&salt(&mut c).await?, &user, market, addr));
    OsRng.try_fill_bytes(&mut nonce[16..]).map_err(|_| DOMAIN)?;
    let intent = Intent {
        chain,
        contract,
        market,
        order,
        nonce,
        expiry: (now() + 600) as u64,
    };
    Ok(Json(
        json!({"typedData":intent.typed(),"digest":hexword(intent.digest())}),
    ))
}

pub async fn authorize(
    c: &mut SqliteConnection,
    user: &str,
    scope: &str,
    order: Option<LimitOrder>,
    wallet: Option<&Wallet>,
    t: i64,
) -> Result<Option<Authorization>, Error> {
    let Some(wallet) = wallet else {
        return Ok(None);
    };
    let order = order.ok_or(BAD)?;
    check_limits(order)?;
    let addr = decode::<20>(&wallet.signer)
        .filter(|s| *s != [0; 20])
        .ok_or(BAD)?;
    let nonce = decode::<32>(&wallet.nonce).ok_or(BAD)?;
    let signature = decode::<65>(&wallet.signature).ok_or(BAD)?;
    let (chain, contract) = domain(c).await?;
    let market = market_id(scope);
    if wallet.expiry <= t as u64
        || wallet.expiry > (t + 600) as u64
        || nonce[..16] != nonce_prefix(&salt(c).await?, user, market, addr)
    {
        return Err(BAD);
    }
    let intent = Intent {
        chain,
        contract,
        market,
        order,
        nonce,
        expiry: wallet.expiry,
    };
    let digest = intent.digest();
    if recover(digest, signature) != Some(addr) {
        return Err(BAD);
    }
    let signer = hexword(addr);
    let nonce = hexword(nonce);
    let accepted = sqlx::query("INSERT OR IGNORE INTO tape_nonces(signer,nonce) VALUES(?,?)")
        .bind(&signer)
        .bind(&nonce)
        .execute(c)
        .await?;
    if accepted.rows_affected() != 1 {
        return Err(Error(
            StatusCode::CONFLICT,
            "This signed order nonce was already used.",
        ));
    }
    let (outcome, side) = numbers(order.outcome, order.side);
    Ok(Some(Authorization {
        signer,
        digest: hexword(digest),
        signature: hexword(signature),
        nonce,
        expiry: wallet.expiry,
        market_id: hexword(market),
        outcome,
        side,
        price: order.price,
        shares: order.quantity,
        chain_id: chain,
        contract: hexword(contract),
    }))
}

pub async fn append(
    c: &mut SqliteConnection,
    scope: &str,
    user: Option<&str>,
    matches: &[Matched],
    t: i64,
) -> Result<(), Error> {
    if matches.is_empty() {
        return Ok(());
    }
    let salt = salt(c).await?;
    let market = market_id(scope);
    let id = hexword(market);
    let configured: (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT chain_id,contract FROM tape_config WHERE id=1")
            .fetch_one(&mut *c)
            .await?;
    let (chain, contract_addr) = match configured {
        (None, None) => (0, [0; 20]),
        (Some(chain @ (31337 | 421614)), Some(contract)) => (
            chain,
            decode::<20>(&contract)
                .filter(|v| *v != [0; 20])
                .ok_or(DOMAIN)?,
        ),
        _ => return Err(DOMAIN),
    };
    let contract = hexword(contract_addr);
    let mut seq:i64=sqlx::query_scalar("SELECT coalesce(max(seq),0) FROM tape_fills WHERE chain_id=? AND contract=? AND market_id=?")
        .bind(chain).bind(&contract).bind(&id).fetch_one(&mut *c).await?;
    for m in matches {
        seq += 1;
        let actor = |name: &str| {
            tag(
                &salt,
                if name == "@viewer" {
                    user.expect("private desk")
                } else {
                    name
                },
            )
        };
        let maker = actor(&m.maker);
        let taker = actor(&m.taker);
        let source = if matches!(scope, "mesa" | "featured") {
            if m.taker == "@scenario" {
                "private_scenario_counterparty"
            } else {
                "private_seed"
            }
        } else if scope.starts_with("7072616374696365") {
            if m.taker.starts_with('@') && m.maker.starts_with('@') {
                "practice_automated"
            } else if !m.taker.starts_with('@') && !m.maker.starts_with('@') {
                "practice_peer"
            } else {
                "practice_participant"
            }
        } else if m.maker.starts_with('@') {
            "community_seed"
        } else {
            "community_peer"
        };
        let fid = hexword(abi(&[
            hash("lineholt:fill:v1"),
            hash(&salt),
            word(chain as u64),
            address(contract_addr),
            market,
            word(seq as u64),
        ]));
        let (outcome, side) = numbers(m.outcome, m.side);
        let auth = m.taker_auth.as_ref().or(m.maker_auth.as_ref());
        let zero = hexword([0u8; 32]);
        let proof = |a: &Option<Authorization>| {
            a.as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(store::storage_error)
        };
        sqlx::query("INSERT INTO tape_fills(market_id,seq,fill_id,outcome,side,price,shares,maker_tag,taker_tag,signer,order_digest,created_at,market,source,maker_auth,taker_auth,chain_id,contract) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&id).bind(seq).bind(fid).bind(outcome).bind(side).bind(m.price).bind(m.shares).bind(maker).bind(taker)
            .bind(auth.map_or(ZERO_ADDRESS,|a|&a.signer)).bind(auth.map_or(zero.as_str(),|a|&a.digest))
            .bind(t).bind(scope).bind(source).bind(proof(&m.maker_auth)?).bind(proof(&m.taker_auth)?).bind(chain).bind(&contract).execute(&mut *c).await?;
    }
    Ok(())
}

pub fn command_digest(original: Vec<u8>, wallet: Option<&Wallet>) -> Result<Vec<u8>, Error> {
    let Some(wallet) = wallet else {
        return Ok(original);
    };
    Ok(abi(&[
        hash("lineholt:authorized-request:v1"),
        hash(&original),
        hash(serde_json::to_vec(wallet).map_err(store::storage_error)?),
    ])
    .to_vec())
}
