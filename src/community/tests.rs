use super::*;
use crate::engine::{Outcome, Side};
use crate::{App, COOKIE};
use std::{collections::HashMap, sync::Arc};

async fn app(path: &std::path::Path) -> Shared {
    Arc::new(App {
        db: store::open(path).await.unwrap(),
        cookie_path: "/",
        practice_slot: Default::default(),
        origin: "http://localhost:8080".into(),
        assets: HashMap::new(),
    })
}
async fn browser(app: &App) -> HeaderMap {
    let (_, token) = store::resume(&app.db, None, now()).await.unwrap();
    let mut h = HeaderMap::new();
    h.insert("origin", app.origin.parse().unwrap());
    h.insert("content-type", "application/json".parse().unwrap());
    h.insert(
        "cookie",
        format!("{COOKIE}={}", token.unwrap()).parse().unwrap(),
    );
    h
}
fn body(v: Value) -> Result<Bytes, BytesRejection> {
    Ok(Bytes::from(v.to_string()))
}
fn listing(id: &str) -> Value {
    json!({"requestId":id,"title":"California paper exercise","question":"Will the paper outcome occur?",
        "rules":"Resolve using the published paper rules.","source":"/geography/evidence.json","closeAt":now()+3600})
}
async fn send(app: &Shared, id: &str, h: &HeaderMap, p: Value) -> Result<Value, Error> {
    Ok(
        action(State(app.clone()), Path(id.into()), h.clone(), body(p))
            .await?
            .0,
    )
}
async fn read(app: &Shared, id: &str, h: &HeaderMap) -> Value {
    get_room(State(app.clone()), Path(id.into()), h.clone())
        .await
        .unwrap()
        .0
}
async fn close_at(app: &App, id: &str, t: i64) {
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let mut r = load(&mut tx, id).await.unwrap();
    r.listing.close_at = t;
    sqlx::query("UPDATE community_rooms SET close_at=? WHERE id=?")
        .bind(t)
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    save(&mut tx, &r, Changes::default(), now()).await.unwrap();
    tx.commit().await.unwrap();
}
fn order(request: &str, side: &str, outcome: &str, price: i64, quantity: i64) -> Value {
    json!({"requestId":request,"type":"order","side":side,"outcome":outcome,"price":price,"quantity":quantity})
}
#[tokio::test]
async fn two_sided_cross_market_reserves_creator_settlement_persistence_and_retries() {
    let path = crate::tests::DatabaseFile::new();
    let mut service = app(&path).await;
    let a = browser(&service).await;
    let b = browser(&service).await;
    let c = browser(&service).await;
    let publication = listing("publish");
    let first = create(State(service.clone()), a.clone(), body(publication.clone()))
        .await
        .unwrap()
        .0;
    let id = first["meta"]["id"].as_str().unwrap();
    let retry = create(State(service.clone()), a.clone(), body(publication))
        .await
        .unwrap()
        .0;
    assert_eq!(retry["meta"]["id"], id);
    assert_eq!(retry["meta"]["isCreator"], true);
    let public = catalog(State(service.clone()), b.clone()).await.unwrap().0;
    assert_eq!(public["events"][0]["id"], id);
    assert_eq!(public["events"][0]["isCreator"], false);
    assert!(public["events"][0].get("rules").is_none());
    assert_eq!(
        read(&service, id, &b).await["meta"]["source"],
        "/geography/evidence.json"
    );
    let p = order("rest", "buy", "yes", 50, 10);
    let (l, r) = tokio::join!(
        send(&service, id, &a, p.clone()),
        send(&service, id, &a, p.clone())
    );
    let original = l.unwrap();
    assert_eq!(r.unwrap()["version"], 2);
    let oid = original["orders"][0]["id"].as_i64().unwrap();
    assert_eq!(original["account"]["reserved"], 500);
    assert_eq!(original["chart"], json!([]));
    assert_eq!(
        send(&service, id, &a, order("rest", "buy", "yes", 50, 9))
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    let mut stale = order("unseen", "buy", "no", 50, 2);
    stale["expectedVersion"] = json!(1);
    assert_eq!(
        send(&service, id, &b, stale).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    let other = send(&service, id, &b, order("take", "buy", "no", 50, 6))
        .await
        .unwrap();
    assert_eq!(other["account"]["reserved"], 0);
    assert_eq!(other["account"]["available"], 999700);
    assert_eq!(other["account"]["positions"]["no"], 6);
    assert_eq!(other["orders"], json!([]));
    assert_eq!(other["chart"][0]["price"], 50);
    let maker = read(&service, id, &a).await;
    assert_eq!(maker["account"]["reserved"], 200);
    assert_eq!(maker["orders"][0]["remaining"], 4);
    assert_eq!(maker["account"]["positions"]["yes"], 6);
    assert_eq!(
        send(
            &service,
            id,
            &b,
            json!({"requestId":"deny","type":"cancel","orderId":oid})
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        send(&service, id, &a, order("self", "sell", "yes", 50, 2))
            .await
            .unwrap_err()
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let multi = send(&service, id, &c, order("levels", "buy", "yes", 52, 101))
        .await
        .unwrap();
    assert_eq!(multi["account"]["available"], 994848);
    assert_eq!(multi["chart"][1]["quantity"], 100);
    assert_eq!(multi["chart"][2]["price"], 52);
    assert_eq!(multi["meta"]["tradedShares"], 107);
    send(
        &service,
        id,
        &a,
        json!({"requestId":"release","type":"cancel","orderId":oid}),
    )
    .await
    .unwrap();
    let no_bid = send(&service, id, &b, order("sell-no", "sell", "no", 50, 3))
        .await
        .unwrap();
    assert_eq!(no_bid["account"]["reservedPositions"]["no"], 3);
    let unwind = send(&service, id, &a, order("sell-yes", "sell", "yes", 50, 3))
        .await
        .unwrap();
    assert_eq!(unwind["account"]["positions"]["yes"], 3);
    assert_eq!(unwind["account"]["available"], 999850);
    let second = create(
        State(service.clone()),
        a.clone(),
        body(listing("next-room")),
    )
    .await
    .unwrap()
    .0;
    let id2 = second["meta"]["id"].as_str().unwrap();
    send(
        &service,
        id2,
        &a,
        order("another-reserve", "buy", "yes", 10, 100),
    )
    .await
    .unwrap();
    send(
        &service,
        id,
        &a,
        order("resting-sell", "sell", "yes", 90, 3),
    )
    .await
    .unwrap();
    let positions = catalog(State(service.clone()), a.clone()).await.unwrap().0;
    assert_eq!(positions["portfolio"].as_array().unwrap().len(), 2);
    assert_eq!(
        positions["wallet"],
        json!({"available":998850,"reserved":1000})
    );
    let row = positions["portfolio"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap();
    assert_eq!(row["reservedPositions"]["yes"], 3);
    let resolve = json!({"requestId":"resolve","type":"resolve","result":"yes"});
    assert_eq!(
        send(&service, id, &a, resolve.clone()).await.unwrap_err().0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    close_at(&service, id, now() - 1).await;
    assert_eq!(
        send(&service, id, &b, resolve.clone()).await.unwrap_err().0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(&service, id, &c, order("late", "buy", "yes", 60, 1))
            .await
            .unwrap_err()
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let paid = send(&service, id, &a, resolve.clone()).await.unwrap();
    assert_eq!(paid["market"]["result"], "yes");
    assert_eq!(paid["account"]["available"], 999150);
    assert_eq!(paid["account"]["reserved"], 1000);
    assert_eq!(paid["orders"], json!([]));
    assert_eq!(
        send(&service, id, &a, resolve).await.unwrap()["version"],
        paid["version"]
    );
    assert_eq!(read(&service, id, &b).await["account"]["available"], 999850);
    assert_eq!(
        read(&service, id, &c).await["account"]["available"],
        1004948
    );
    assert_eq!(
        catalog(State(service.clone()), a.clone()).await.unwrap().0["portfolio"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    service.db.close().await;
    service = app(&path).await;
    assert_eq!(read(&service, id, &a).await["meta"]["result"], "yes");
    close_at(&service, id2, now() - VOID_DELAY - 1).await;
    let expired = read(&service, id2, &a).await;
    assert_eq!(expired["meta"]["result"], "void");
    assert_eq!(expired["account"]["available"], 1000150);
    assert_eq!(expired["account"]["reserved"], 0);
    assert_eq!(
        catalog(State(service.clone()), a.clone()).await.unwrap().0["portfolio"],
        json!([])
    );
    service.db.close().await;
}
#[tokio::test]
async fn invalid_publications_leave_no_rows_or_request_reservations() {
    let path = crate::tests::DatabaseFile::new();
    let service = app(&path).await;
    let desk = browser(&service).await;
    for (key, value) in [
        ("source", json!("javascript:abc")),
        ("source", json!("//localhost/path")),
        ("source", json!("https://guest@localhost/")),
        ("question", json!("short")),
        ("title", json!(" ")),
        ("rules", json!("none")),
        ("closeAt", json!(now() - 1)),
        ("closeAt", json!(now() + 6 * DAY)),
    ] {
        let mut p = listing("again");
        p[key] = value;
        assert_eq!(
            create(State(service.clone()), desk.clone(), body(p))
                .await
                .unwrap_err()
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let new = create(State(service.clone()), desk.clone(), body(listing("again")))
        .await
        .unwrap()
        .0;
    assert_eq!(new["version"], 1);
    let mut foreign = desk;
    foreign.insert("origin", "http://localhost:8081".parse().unwrap());
    assert_eq!(
        create(State(service.clone()), foreign, body(listing("another")))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
    service.db.close().await;
}
#[test]
fn legacy_mesa_json_acquires_empty_tape_and_records_actual_fill_levels() {
    let mut legacy = serde_json::to_value(crate::Terminal::new()).unwrap();
    legacy["market"].as_object_mut().unwrap().remove("chart");
    let mut s: crate::Terminal = serde_json::from_value(legacy).unwrap();
    assert!(s.market.chart.is_empty());
    s.apply(
        &crate::Action::Order {
            side: Side::Buy,
            outcome: Outcome::Yes,
            price: 43,
            quantity: 220,
        },
        11,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(s.market.chart).unwrap(),
        json!([{"at":11,"price":42,"quantity":80},{"at":11,"price":43,"quantity":140}])
    );
}
