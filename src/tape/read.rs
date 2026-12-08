use super::*;
use axum::extract::{Path, Query};
use sqlx::{sqlite::SqliteRow, QueryBuilder, Row, Sqlite};

#[derive(Deserialize)]
pub struct Filter {
    pub(super) mine: Option<bool>,
    pub(super) market: Option<String>,
    pub(super) limit: Option<u16>,
    pub(super) status: Option<String>,
    pub(super) audience: Option<String>,
}

const SELECT: &str = "SELECT f.*,b.first_seq,b.last_seq,b.tx_hash,b.block_number,b.root
 FROM tape_fills f LEFT JOIN tape_batches b ON b.chain_id=f.chain_id AND b.contract=f.contract
 AND b.market_id=f.market_id AND f.seq BETWEEN b.first_seq AND b.last_seq";
pub(super) async fn config(c: &mut SqliteConnection) -> Result<Value, Error> {
    let (chain, contract, status, heartbeat): (Option<i64>, Option<String>, String, i64) =
        sqlx::query_as("SELECT chain_id,contract,status,heartbeat_at FROM tape_config WHERE id=1")
            .fetch_one(c)
            .await?;
    let status = if chain.is_some() && (!fresh_heartbeat(heartbeat) || status == "offline") {
        "disconnected"
    } else {
        &status
    };
    Ok(
        json!({"chainId":chain,"contract":contract,"status":status,"lastHeartbeat":(heartbeat>0).then_some(heartbeat)}),
    )
}
fn field(r: &SqliteRow, name: &str) -> String {
    r.get::<String, _>(name)
}
fn int(r: &SqliteRow, name: &str) -> i64 {
    r.get(name)
}
fn value(r: &SqliteRow) -> Result<Value, Error> {
    let auth = |key: &str| {
        r.get::<Option<String>, _>(key)
            .map(|s| serde_json::from_str::<Value>(&s))
            .transpose()
            .map_err(store::storage_error)
    };
    let anchor=r.get::<Option<String>,_>("tx_hash").map(|tx|json!({"txHash":tx,"firstSeq":int(r,"first_seq"),"lastSeq":int(r,"last_seq"),
        "blockNumber":int(r,"block_number"),"root":field(r,"root"),"chainId":int(r,"chain_id"),"contract":field(r,"contract")}));
    Ok(
        json!({"fillId":field(r,"fill_id"),"market":field(r,"market"),"marketId":field(r,"market_id"),"seq":int(r,"seq"),
        "at":int(r,"created_at"),"outcome":int(r,"outcome"),"side":int(r,"side"),"price":int(r,"price"),"shares":int(r,"shares"),
        "makerTag":field(r,"maker_tag"),"takerTag":field(r,"taker_tag"),"signer":field(r,"signer"),"orderDigest":field(r,"order_digest"),
        "source":field(r,"source"),"makerAuth":auth("maker_auth")?,"takerAuth":auth("taker_auth")?,
        "chainId":int(r,"chain_id"),"contract":field(r,"contract"),"status":if anchor.is_some(){"confirmed"}else if int(r,"chain_id")==0{"offline"}else{"pending"},"anchor":anchor}),
    )
}
pub async fn list(
    State(app): State<Shared>,
    h: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Json<Value>, Error> {
    if f.market.as_deref().is_some_and(|s| !market_ok(s)) {
        return Err(BAD);
    }
    let mut tx = app.db.begin().await?;
    let mut q = QueryBuilder::<Sqlite>::new(SELECT);
    q.push(" WHERE 1=1 ");
    if let Some(m) = f.market {
        q.push(" AND f.market_id=")
            .push_bind(hexword(market_id(&m)));
    }
    if f.mine.unwrap_or(false) {
        let user = owner(&mut tx, &h).await?;
        let mine = tag(&salt(&mut tx).await?, &user);
        q.push(" AND (f.maker_tag=")
            .push_bind(mine.clone())
            .push(" OR f.taker_tag=")
            .push_bind(mine)
            .push(")");
    }
    match f.audience.as_deref() {
        Some("visitor") => {
            q.push(" AND f.source!='practice_automated'");
        }
        Some("automated") => {
            q.push(" AND f.source='practice_automated'");
        }
        Some(_) => return Err(BAD),
        None => {}
    }
    match f.status.as_deref() {
        Some("confirmed") => {
            q.push(" AND b.tx_hash IS NOT NULL");
        }
        Some("pending") => {
            q.push(" AND b.tx_hash IS NULL AND f.chain_id<>0");
        }
        Some("offline") => {
            q.push(" AND f.chain_id=0");
        }
        None => {}
        _ => return Err(BAD),
    }
    q.push(" ORDER BY f.created_at DESC,f.market_id,f.seq DESC LIMIT ")
        .push_bind(i64::from(f.limit.unwrap_or(30).clamp(1, 100)));
    let rows = q.build().fetch_all(&mut *tx).await?;
    let fills = rows.iter().map(value).collect::<Result<Vec<_>, _>>()?;
    let cfg = config(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"config":cfg,"fills":fills})))
}
pub(super) fn leaf(r: &SqliteRow) -> Result<Word, Error> {
    let w = |name| decode::<32>(&field(r, name)).ok_or(BAD);
    Ok(abi(&[
        w("market_id")?,
        word(int(r, "seq") as u64),
        w("fill_id")?,
        word(int(r, "outcome") as u64),
        word(int(r, "side") as u64),
        word(int(r, "price") as u64),
        word(int(r, "shares") as u64),
        w("maker_tag")?,
        w("taker_tag")?,
        address(decode::<20>(&field(r, "signer")).ok_or(BAD)?),
        w("order_digest")?,
    ]))
}
pub(super) fn merkle(mut nodes: Vec<Word>, mut idx: usize) -> (Word, Vec<Word>) {
    let mut proof = Vec::new();
    while nodes.len() > 1 {
        proof.push(*nodes.get(idx ^ 1).unwrap_or(&nodes[idx]));
        nodes = nodes
            .chunks(2)
            .map(|p| pair(p[0], *p.get(1).unwrap_or(&p[0])))
            .collect();
        idx /= 2;
    }
    (nodes[0], proof)
}
pub async fn detail(
    State(app): State<Shared>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Error> {
    let missing = || Error(StatusCode::NOT_FOUND, "Paper fill not found.");
    let id = hexword(decode::<32>(&id).ok_or_else(missing)?);
    let mut tx = app.db.begin().await?;
    let row = sqlx::query(&format!("{SELECT} WHERE f.fill_id=?"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(missing)?;
    let this_leaf = leaf(&row)?;
    let mut proof = Vec::new();
    if let Some(first) = row.get::<Option<i64>, _>("first_seq") {
        let last = int(&row, "last_seq");
        let bad_root = || {
            Error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Confirmed batch proof did not reconcile.",
            )
        };
        if first < 1 || last < first || last - first >= 1024 {
            return Err(bad_root());
        }
        let rows=sqlx::query("SELECT * FROM tape_fills WHERE market_id=? AND chain_id=? AND contract=? AND seq BETWEEN ? AND ? ORDER BY seq")
            .bind(field(&row,"market_id")).bind(int(&row,"chain_id")).bind(field(&row,"contract")).bind(first).bind(last).fetch_all(&mut *tx).await?;
        if rows.len() != (last - first + 1) as usize {
            return Err(bad_root());
        }
        let nodes = rows.iter().map(leaf).collect::<Result<Vec<_>, _>>()?;
        let (root, siblings) = merkle(nodes, (int(&row, "seq") - first) as usize);
        if Some(root) != decode(&field(&row, "root")) {
            return Err(bad_root());
        }
        proof = siblings.into_iter().map(hexword).collect();
    }
    let cfg = config(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"config":cfg,"fill":value(&row)?,"proof":proof,"leaf":hexword(this_leaf)}),
    ))
}
