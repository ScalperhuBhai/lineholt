use super::*;
use crate::{store, App, COOKIE};
use axum::{body::Bytes, extract::Path, http::HeaderMap};
use serde_json::json;
use sha2::{Digest, Sha256};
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
async fn session(app: &App) -> HeaderMap {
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
async fn send(app: &Shared, room: &str, h: &HeaderMap, command: Value) -> Result<Value, Error> {
    Ok(community::action(
        State(app.clone()),
        Path(room.to_owned()),
        h.clone(),
        Ok(Bytes::from(command.to_string())),
    )
    .await?
    .0)
}
#[tokio::test]
async fn atomic_tick_recovery_anonymous_view_normal_visitor_actions_and_committed_redemption() {
    let path = crate::tests::DatabaseFile::new();
    let mut service = app(&path).await;
    let t = now();
    let start = t.div_euclid(HOUR) * HOUR;
    advance(&service.db, t).await.unwrap();
    let initial = feed(State(service.clone())).await.unwrap().0;
    assert_eq!(initial["kind"], "practice");
    assert!(!initial["chart"].as_array().unwrap().is_empty());
    let id = initial["id"].as_str().unwrap().to_owned();
    assert_eq!(initial["tape"][0]["maker"], "Quote desk");
    assert_eq!(initial["tape"][0]["taker"], "Flow desk");
    for key in [
        "seed",
        "reveal",
        "account",
        "orders",
        "owner",
        "participants",
    ] {
        assert!(initial.get(key).is_none());
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(&service.db)
            .await
            .unwrap(),
        0
    );
    let h = session(&service).await;
    let opening = community::get_room(State(service.clone()), Path(id.clone()), h.clone())
        .await
        .unwrap()
        .0;
    assert_eq!(opening["meta"]["kind"], "practice");
    assert_eq!(opening["practice"]["commitment"], initial["commitment"]);
    assert!(opening["practice"]["reveal"].is_null());
    let buy = json!({"requestId":"entry","type":"order","side":"buy","outcome":"yes","price":99,"quantity":1});
    let traded = send(&service, &id, &h, buy.clone()).await.unwrap();
    let paid = traded["chart"].as_array().unwrap().last().unwrap()["price"]
        .as_i64()
        .unwrap();
    assert_eq!(traded["account"]["positions"]["yes"], 1);
    assert_eq!(traded["account"]["available"], 1_000_000 - paid);
    assert_eq!(
        traded["tape"].as_array().unwrap().last().unwrap()["taker"],
        "Visitor"
    );
    let repeat = send(&service, &id, &h, buy.clone()).await.unwrap();
    assert_eq!(repeat["version"], traded["version"]);
    let resting=send(&service,&id,&h,json!({"requestId":"rest","type":"order","side":"buy","outcome":"yes","price":1,"quantity":100})).await.unwrap();
    assert_eq!(resting["account"]["reserved"], 100);
    let order_id = resting["orders"][0]["id"].clone();
    let cancelled = send(
        &service,
        &id,
        &h,
        json!({"requestId":"cancel","type":"cancel","orderId":order_id}),
    )
    .await
    .unwrap();
    assert_eq!(cancelled["account"]["reserved"], 0);
    let rest=send(&service,&id,&h,json!({"requestId":"rest2","type":"order","side":"buy","outcome":"yes","price":1,"quantity":101})).await.unwrap();
    assert_eq!(rest["account"]["reserved"], 101);
    let portfolio = community::catalog(State(service.clone()), h.clone())
        .await
        .unwrap()
        .0;
    assert_eq!(portfolio["portfolio"][0]["positions"]["yes"], 1);
    assert_eq!(
        send(
            &service,
            &id,
            &h,
            json!({"requestId":"bad","type":"resolve","result":"yes"})
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    service.db.close().await;
    service = app(&path).await;
    let a = feed(State(service.clone())).await.unwrap().0;
    let (update1, update2) = tokio::join!(advance(&service.db, t), advance(&service.db, t));
    update1.unwrap();
    update2.unwrap();
    let b = feed(State(service.clone())).await.unwrap().0;
    assert_eq!(a["version"], b["version"]);
    assert_eq!(a["tape"], b["tape"]);
    if t + TICK < start + HOUR {
        advance(&service.db, t + TICK).await.unwrap();
        let next = feed(State(service.clone())).await.unwrap().0;
        assert_eq!(
            next["version"].as_i64().unwrap(),
            b["version"].as_i64().unwrap() + 1
        );
        assert!(next["tradedShares"].as_i64() > b["tradedShares"].as_i64());
    }
    // The service was down for three days. Only the old and current rounds exist.
    let later = start + 72 * HOUR + 37;
    advance(&service.db, later).await.unwrap();
    let new = feed(State(service.clone())).await.unwrap().0;
    assert_ne!(new["id"], id);
    assert_eq!(new["chart"].as_array().unwrap().len(), 1);
    assert_eq!(new["updatedAt"], later);
    let closed = community::get_room(State(service.clone()), Path(id.clone()), h.clone())
        .await
        .unwrap()
        .0;
    let seed = hex::decode(closed["practice"]["reveal"].as_str().unwrap()).unwrap();
    assert_eq!(
        closed["practice"]["commitment"],
        hex::encode(Sha256::digest(&seed))
    );
    let yes = seed[0].is_multiple_of(2);
    assert_eq!(closed["market"]["result"], if yes { "yes" } else { "no" });
    assert_eq!(
        closed["account"]["available"],
        1_000_000 - paid + if yes { 100 } else { 0 }
    );
    assert_eq!(closed["account"]["reserved"], 0);
    assert_eq!(closed["account"]["positions"], json!({"yes":0,"no":0}));
    let catalog = community::catalog(State(service.clone()), h)
        .await
        .unwrap()
        .0;
    assert_eq!(catalog["events"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["events"][0]["id"], new["id"]);
    assert_eq!(catalog["portfolio"], json!([]));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM community_rooms")
            .fetch_one(&service.db)
            .await
            .unwrap(),
        2
    );
    service.db.close().await;
}

#[test]
fn schedule_parses_bounds_and_runs_ten_minutes_past_the_boundary() {
    assert_eq!(Schedule::parse(None, None), Ok(None));
    assert_eq!(Schedule::parse(Some("0"), Some("9")), Ok(None));
    let s = Schedule::parse(Some("7200"), None).unwrap().unwrap();
    assert_eq!(
        s,
        Schedule {
            every: 7200,
            burst: 2
        }
    );
    for bad in ["59", "86401", "-5", "2h"] {
        assert!(Schedule::parse(Some(bad), None).is_err());
    }
    assert!(Schedule::parse(Some("60"), Some("0")).is_err());
    assert!(Schedule::parse(Some("60"), Some("9")).is_err());
    let day = 20_000 * 86_400;
    assert_eq!(s.next_run(day), day + 600);
    assert_eq!(s.next_run(day + 600), day + 7800);
    assert_eq!(s.next_run(day - 1), day + 600);
    let minute = Schedule::parse(Some("60"), Some("1")).unwrap().unwrap();
    assert_eq!(minute.next_run(day + 30), day + 60);
}

#[tokio::test]
async fn burst_of_ticks_records_automated_fills_in_one_round() {
    let path = crate::tests::DatabaseFile::new();
    let service = app(&path).await;
    let t = now().div_euclid(HOUR) * HOUR + 600;
    for i in 0..2 {
        advance(&service.db, t + i * TICK).await.unwrap();
    }
    let rooms: i64 =
        sqlx::query_scalar("SELECT count(*) FROM community_rooms WHERE creator='@practice'")
            .fetch_one(&service.db)
            .await
            .unwrap();
    assert_eq!(rooms, 1);
    let feed = feed(State(service.clone())).await.unwrap().0;
    assert!(feed["tape"].as_array().unwrap().len() >= 2);
    service.db.close().await;
}
