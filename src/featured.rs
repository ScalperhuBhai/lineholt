use crate::{
    cookie, now, posted_json,
    store::{self, BookKind, Error},
    Action, Command, Shared, Terminal,
};
use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;

const ID: &str = "la-wildfire";

fn definition() -> Value {
    json!({
        "id":ID,
        "kind":"featured",
        "title":"Los Angeles wildfire rehearsal",
        "question":"Will at least 100 acres burn in the Los Angeles County exercise zone during the simulated August window?",
        "creator":"Lineholt seed desk",
        "source":"/api/featured/rules",
        "rules":"Use the selected paper observation. At least 100 acres resolves Yes. Below 100 acres resolves No. Missing evidence resolves Void. Yes and No pay 100 cents per winning share. Void pays 50 cents per share on either side.",
        "scenarios":{"yes":{"acres":120},"no":{"acres":35},"void":{"acres":null}},
        "seedDesk":{"name":"Lineholt seed desk","unit":"paper credits","initialBestYesBidCents":40,"initialBestYesAskCents":42},
        "evidenceType":"fictional scenario"
    })
}

pub async fn seed(db: &SqlitePool) -> Result<(), Error> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS featured_template(
        id TEXT PRIMARY KEY,meta TEXT NOT NULL,state TEXT NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS featured_accounts(
        session_id BLOB PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
        state TEXT NOT NULL) WITHOUT ROWID;",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO featured_template(id,meta,state) VALUES(?,?,?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(ID)
    .bind(definition().to_string())
    .bind(serde_json::to_string(&Terminal::new()).map_err(store::storage_error)?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn metadata(db: &SqlitePool) -> Result<Value, Error> {
    let saved: String = sqlx::query_scalar("SELECT meta FROM featured_template WHERE id=?")
        .bind(ID)
        .fetch_one(db)
        .await?;
    serde_json::from_str(&saved).map_err(store::storage_error)
}

pub async fn rules(State(app): State<Shared>) -> Result<Json<Value>, Error> {
    Ok(Json(metadata(&app.db).await?))
}

async fn view(db: &SqlitePool, state: Terminal) -> Result<Json<Value>, Error> {
    let mut data = serde_json::to_value(state).map_err(store::storage_error)?;
    data["meta"] = metadata(db).await?;
    Ok(Json(data))
}

pub async fn state(State(app): State<Shared>, h: HeaderMap) -> Result<Json<Value>, Error> {
    let id = store::key(cookie(&h).ok_or(store::UNAUTHORIZED)?);
    let saved: Option<String> = sqlx::query_scalar(BookKind::Featured.select())
        .bind(id)
        .bind(now())
        .fetch_optional(&app.db)
        .await?;
    let state =
        serde_json::from_str(&saved.ok_or(store::UNAUTHORIZED)?).map_err(store::storage_error)?;
    view(&app.db, state).await
}

pub async fn action(
    State(app): State<Shared>,
    h: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, Error> {
    let req: Command = posted_json(&app, &h, body)?;
    let token = cookie(&h).ok_or(store::UNAUTHORIZED)?;
    if matches!(req.action, Action::Bid { .. } | Action::Withdraw) {
        return Err(Error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Use the broker placement desk for a paper indication.",
        ));
    }
    let state = store::apply_to(
        &app.db,
        BookKind::Featured,
        token,
        &req.request_id,
        &req.action,
        req.expected_version,
        now(),
    )
    .await?;
    view(&app.db, state).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Outcome, ResultFixture, Side};

    #[tokio::test]
    async fn seeded_wildfire_survives_restart_and_keeps_each_rehearsal_independent() {
        let file = crate::tests::DatabaseFile::new();
        let db = store::open(&file).await.unwrap();
        seed(&db).await.unwrap();
        let meta = metadata(&db).await.unwrap();
        assert_eq!(meta["id"], "la-wildfire");
        assert_eq!(meta["seedDesk"]["name"], "Lineholt seed desk");
        let a = store::resume(&db, None, 100).await.unwrap().1.unwrap();
        let b = store::resume(&db, None, 100).await.unwrap().1.unwrap();
        let buy = Action::Order {
            side: Side::Buy,
            outcome: Outcome::Yes,
            price: 42,
            quantity: 85,
        };
        let state = store::apply_to(&db, BookKind::Featured, &a, "order1", &buy, Some(1), 101)
            .await
            .unwrap();
        assert_eq!(
            (state.account.positions.yes, state.account.reserved),
            (80, 210)
        );
        let order = state.orders[0].id;
        assert_eq!(
            store::apply_to(&db, BookKind::Featured, &a, "order1", &buy, Some(1), 102)
                .await
                .unwrap()
                .version,
            state.version
        );
        store::apply_to(
            &db,
            BookKind::Featured,
            &a,
            "cancel1",
            &Action::Cancel { order_id: order },
            None,
            103,
        )
        .await
        .unwrap();
        let redeemed = store::apply_to(
            &db,
            BookKind::Featured,
            &a,
            "pay1",
            &Action::Replay {
                result: ResultFixture::Yes,
            },
            None,
            104,
        )
        .await
        .unwrap();
        assert_eq!(redeemed.account.available, 1_004_640);
        assert_eq!(redeemed.account.positions.yes, 0);
        assert_eq!(
            store::read(&db, &a, 104).await.unwrap().account.available,
            1_000_000
        );
        db.close().await;
        let reopened = store::open(&file).await.unwrap();
        seed(&reopened).await.unwrap();
        let load_state = async |token: &str| -> Terminal {
            let text: String = sqlx::query_scalar(BookKind::Featured.select())
                .bind(store::key(token))
                .bind(105)
                .fetch_one(&reopened)
                .await
                .unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(load_state(&a).await.market.result, Some(ResultFixture::Yes));
        let independent = load_state(&b).await;
        assert_eq!(independent.account.available, 1_000_000);
        assert_eq!(independent.market.book.yes.asks[0].quantity, 80);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM featured_template")
                .fetch_one(&reopened)
                .await
                .unwrap(),
            1
        );
        reopened.close().await;
    }
}
