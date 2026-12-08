use super::*;
use crate::community_book::{Changes, Listing, Room};
use crate::store::BookKind;
use crate::{Action, App, Shared};
use axum::extract::{Path, Query};
use k256::ecdsa::SigningKey;
use sqlx::Row;
use std::sync::Arc;

async fn app(file: &crate::tests::DatabaseFile) -> Shared {
    Arc::new(App {
        db: store::open(file).await.unwrap(),
        cookie_path: "/",
        practice_slot: Default::default(),
        origin: "http://localhost:8080".into(),
        assets: Default::default(),
    })
}
async fn browser(s: &Shared) -> (String, HeaderMap) {
    let token = store::resume(&s.db, None, now()).await.unwrap().1.unwrap();
    let mut h = HeaderMap::new();
    h.insert(
        "cookie",
        format!("lineholt_session={token}").parse().unwrap(),
    );
    h.insert("origin", s.origin.parse().unwrap());
    h.insert("content-type", "application/json".parse().unwrap());
    (token, h)
}
async fn configure(s: &Shared) {
    sqlx::query("UPDATE tape_config SET chain_id=31337,contract=?,status='ready',heartbeat_at=unixepoch() WHERE id=1")
        .bind(hexword([7u8; 20]))
        .execute(&s.db)
        .await
        .unwrap();
}
fn order(outcome: Outcome, price: i64, shares: i64) -> Action {
    Action::Order {
        side: Side::Buy,
        outcome,
        price,
        quantity: shares,
    }
}
async fn sign(s: &Shared, h: &HeaderMap, key: &SigningKey, scope: &str, action: &Action) -> Wallet {
    let Action::Order {
        side,
        outcome,
        price,
        quantity,
    } = action
    else {
        unreachable!()
    };
    let address =
        hexword(&hash(&key.verifying_key().to_encoded_point(false).as_bytes()[1..])[12..]);
    let input = json!({"market":scope,"side":side,"outcome":outcome,"price":price,"quantity":quantity,"signer":address});
    let prepared = prepare(
        State(s.clone()),
        h.clone(),
        Ok(Bytes::from(input.to_string())),
    )
    .await
    .unwrap()
    .0;
    let message = &prepared["typedData"]["message"];
    let digest = decode::<32>(prepared["digest"].as_str().unwrap()).unwrap();
    let (sig, id) = key.sign_prehash_recoverable(&digest).unwrap();
    let mut bytes = sig.to_bytes().to_vec();
    bytes.push(id.to_byte() + 27);
    Wallet {
        signer: address,
        nonce: message["nonce"].as_str().unwrap().into(),
        expiry: message["expiry"].as_u64().unwrap(),
        signature: hexword(bytes),
    }
}
async fn count(s: &Shared) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM tape_fills")
        .fetch_one(&s.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn private_execution_atomic_domain_partition_retry_and_proof() {
    let file = crate::tests::DatabaseFile::new();
    let s = app(&file).await;
    let (token, h) = browser(&s).await;
    let (_, other) = browser(&s).await;
    let t = now();
    let sweep = order(Outcome::Yes, 43, 300);
    store::apply(&s.db, &token, "cross", &sweep, None, t)
        .await
        .unwrap();
    store::apply(&s.db, &token, "cross", &sweep, None, t)
        .await
        .unwrap();
    assert_eq!(count(&s).await, 2);
    configure(&s).await;
    assert!(sqlx::query("UPDATE tape_config SET contract='changed'")
        .execute(&s.db)
        .await
        .is_err());
    store::apply(&s.db, &token, "maker", &Action::Step, None, t)
        .await
        .unwrap();
    let buy_no = order(Outcome::No, 61, 200);
    sqlx::query("CREATE TRIGGER reject_fill BEFORE INSERT ON tape_fills BEGIN SELECT RAISE(ABORT,'simulated failure'); END")
        .execute(&s.db).await.unwrap();
    assert!(store::apply(&s.db, &token, "no", &buy_no, None, t)
        .await
        .is_err());
    assert_eq!(
        store::read(&s.db, &token, t)
            .await
            .unwrap()
            .account
            .positions
            .no,
        0
    );
    sqlx::query("DROP TRIGGER reject_fill")
        .execute(&s.db)
        .await
        .unwrap();
    store::apply(&s.db, &token, "no", &buy_no, None, t)
        .await
        .unwrap();
    let rows = sqlx::query("SELECT * FROM tape_fills WHERE chain_id=31337 ORDER BY seq")
        .fetch_all(&s.db)
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (
            rows[0].get::<i64, _>("seq"),
            rows[0].get::<String, _>("source").as_str()
        ),
        (1, "private_scenario_counterparty")
    );
    assert_eq!(
        (
            rows[1].get::<i64, _>("outcome"),
            rows[1].get::<i64, _>("price"),
            rows[2].get::<i64, _>("price")
        ),
        (1, 60, 61)
    );
    let nodes = rows
        .iter()
        .map(read::leaf)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let (root, siblings) = read::merkle(nodes.clone(), 2);
    assert_eq!(siblings[0], nodes[2]);
    sqlx::query("INSERT INTO tape_batches VALUES(?,1,3,?,12,?,31337,?)")
        .bind(hexword(market_id("mesa")))
        .bind(hexword([4; 32]))
        .bind(hexword(root))
        .bind(hexword([7; 20]))
        .execute(&s.db)
        .await
        .unwrap();
    let fill_id = rows[2].get("fill_id");
    let confirmed = detail(State(s.clone()), Path(fill_id)).await.unwrap().0;
    assert_eq!(confirmed["fill"]["status"], "confirmed");
    assert_eq!(confirmed["proof"][0], hexword(nodes[2]));
    let mine = || {
        Query(read::Filter {
            mine: Some(true),
            market: Some("mesa".into()),
            limit: None,
            status: None,
            audience: None,
        })
    };
    assert_eq!(
        list(State(s.clone()), h, mine()).await.unwrap().0["fills"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(
        list(State(s.clone()), other, mine()).await.unwrap().0["fills"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    s.db.close().await;
    let reopened = app(&file).await;
    assert_eq!(count(&reopened).await, 5);
}

#[tokio::test]
async fn signed_private_orders_bind_session_terms_nonce_expiry_and_resting_maker() {
    let file = crate::tests::DatabaseFile::new();
    let s = app(&file).await;
    crate::featured::seed(&s.db).await.unwrap();
    configure(&s).await;
    let (token, h) = browser(&s).await;
    let (other, _) = browser(&s).await;
    let key = SigningKey::random(&mut OsRng);
    let cmd = order(Outcome::Yes, 42, 85);
    let auth = sign(&s, &h, &key, "featured", &cmd).await;
    let t = now();
    async fn apply(
        s: &Shared,
        user: &str,
        id: &str,
        cmd: &Action,
        w: &Wallet,
        t: i64,
    ) -> Result<crate::Terminal, Error> {
        let c = crate::Command {
            request_id: id.into(),
            action: cmd.clone(),
            expected_version: None,
            wallet: Some(w.clone()),
        };
        store::apply_signed(&s.db, BookKind::Featured, user, &c, t).await
    }
    assert!(apply(&s, &other, "steal", &cmd, &auth, t).await.is_err());
    assert!(
        apply(&s, &token, "change", &order(Outcome::Yes, 43, 85), &auth, t)
            .await
            .is_err()
    );
    assert!(apply(&s, &token, "expire", &cmd, &auth, auth.expiry as i64)
        .await
        .is_err());
    let mut altered = auth.clone();
    altered.signature = hexword([0; 65]);
    assert!(apply(&s, &token, "wrong", &cmd, &altered, t).await.is_err());
    assert!(store::apply_signed(
        &s.db,
        BookKind::Mesa,
        &token,
        &crate::Command {
            request_id: "other_market".into(),
            action: cmd.clone(),
            expected_version: None,
            wallet: Some(auth.clone())
        },
        t
    )
    .await
    .is_err());
    assert_eq!(count(&s).await, 0);
    apply(&s, &token, "valid", &cmd, &auth, t).await.unwrap();
    apply(&s, &token, "valid", &cmd, &auth, t).await.unwrap();
    assert_eq!(
        apply(&s, &token, "duplicate", &cmd, &auth, t)
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    store::apply_to(
        &s.db,
        BookKind::Featured,
        &token,
        "step",
        &Action::Step,
        None,
        t,
    )
    .await
    .unwrap();
    let proofs: Vec<(Option<String>, Option<String>, String)> =
        sqlx::query_as("SELECT maker_auth,taker_auth,signer FROM tape_fills ORDER BY seq")
            .fetch_all(&s.db)
            .await
            .unwrap();
    assert_eq!(proofs.len(), 2);
    assert!(
        proofs[0].1.is_some()
            && proofs[0].0.is_none()
            && proofs[1].0.is_some()
            && proofs[1].1.is_none()
    );
    assert_eq!(proofs[0].2, auth.signer);
    assert_eq!(proofs[0].1, proofs[1].0);
    let rest = order(Outcome::Yes, 1, 3);
    let expired = sign(&s, &h, &key, "featured", &rest).await;
    let state = apply(&s, &token, "rest", &rest, &expired, t).await.unwrap();
    assert!(store::apply_to(
        &s.db,
        BookKind::Featured,
        &token,
        "late",
        &Action::Step,
        None,
        expired.expiry as i64
    )
    .await
    .is_err());
    let id = state.orders[0].id;
    assert_eq!(
        store::apply_to(
            &s.db,
            BookKind::Featured,
            &token,
            "cancel",
            &Action::Cancel { order_id: id },
            None,
            expired.expiry as i64
        )
        .await
        .unwrap()
        .account
        .reserved,
        0
    );
    assert_eq!(count(&s).await, 2);
}

#[tokio::test]
async fn shared_signed_peer_match_carries_both_orders_and_automated_prints_are_marked() {
    let file = crate::tests::DatabaseFile::new();
    let s = app(&file).await;
    configure(&s).await;
    let (_, a) = browser(&s).await;
    let (_, b) = browser(&s).await;
    let t = now();
    let id = hex::encode([9; 12]);
    let r = Room::new(Listing {
        id: id.clone(),
        title: "Fixture".into(),
        creator: "creator".into(),
        question: "Fixture?".into(),
        rules: "Paper exercise".into(),
        source: "fixture".into(),
        created_at: t,
        close_at: t + 3600,
    });
    let mut tx = s.db.begin().await.unwrap();
    crate::community::save(&mut tx, &r, Changes::default(), t)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let key_a = SigningKey::random(&mut OsRng);
    let key_b = SigningKey::random(&mut OsRng);
    let mut signed = Vec::new();
    for (h, key, outcome, quantity) in [(&a, &key_a, Outcome::Yes, 3), (&b, &key_b, Outcome::No, 2)]
    {
        let o = order(outcome, 50, quantity);
        let sig = sign(&s, h, key, &id, &o).await;
        let command = json!({"type":"order","requestId":"my-order","side":"buy","outcome":outcome,"price":50,"quantity":quantity,"wallet":sig});
        let _ = crate::community::action(
            State(s.clone()),
            Path(id.clone()),
            h.clone(),
            Ok(Bytes::from(command.to_string())),
        )
        .await
        .unwrap();
        signed.push(sig);
    }
    let (source, signer, maker, taker): (String, String, String, String) =
        sqlx::query_as("SELECT source,signer,maker_auth,taker_auth FROM tape_fills")
            .fetch_one(&s.db)
            .await
            .unwrap();
    assert_eq!(source, "community_peer");
    assert_eq!(signer, signed[1].signer);
    assert_eq!(
        serde_json::from_str::<Authorization>(&maker)
            .unwrap()
            .signature,
        signed[0].signature
    );
    assert_eq!(
        serde_json::from_str::<Authorization>(&taker)
            .unwrap()
            .signature,
        signed[1].signature
    );
    crate::practice::advance(&s.db, t).await.unwrap();
    let total = count(&s).await;
    assert!(total > 1);
    crate::practice::advance(&s.db, t).await.unwrap();
    assert_eq!(count(&s).await, total);
    let automatic: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tape_fills WHERE source='practice_automated'")
            .fetch_one(&s.db)
            .await
            .unwrap();
    assert_eq!(automatic, total - 1);
}

#[test]
fn eip712_digest_matches_independent_solidity_abi_encoding() {
    let intent = Intent {
        chain: 31337,
        contract: [0x11; 20],
        market: [0x22; 32],
        order: LimitOrder {
            outcome: Outcome::No,
            side: Side::Buy,
            price: 42,
            quantity: 7,
        },
        nonce: [0x33; 32],
        expiry: 1_900_000_000,
    };
    // Computed separately with Foundry cast abi-encode and keccak.
    assert_eq!(
        hexword(intent.digest()),
        "0x2fb2f97c6b47a35d3272ea6566f0ea6cd9eecf495aa53f156216234e71cf140b"
    );
}

#[tokio::test]
async fn old_mesa_receipts_and_preexisting_resting_orders_migrate_without_replaying_history() {
    use sha2::{Digest, Sha256};
    let file = crate::tests::DatabaseFile::new();
    let s = app(&file).await;
    let (token, _) = browser(&s).await;
    let id = store::key(&token);
    let t = now();
    let old = order(Outcome::Yes, 42, 85);
    let mut prior = crate::Terminal::new();
    prior.apply(&old, t).unwrap();
    let serialized = serde_json::to_string(&prior).unwrap();
    assert!(!serialized.contains("authorization"));
    sqlx::query("UPDATE sessions SET state=? WHERE id=?")
        .bind(serialized)
        .bind(&id)
        .execute(&s.db)
        .await
        .unwrap();
    let previous = Sha256::digest(serde_json::to_vec(&old).unwrap()).to_vec();
    sqlx::query("INSERT INTO actions VALUES(?,?,?,?)")
        .bind(&id)
        .bind("legacy")
        .bind(previous)
        .bind(t)
        .execute(&s.db)
        .await
        .unwrap();
    s.db.close().await;
    let s = app(&file).await;
    assert_eq!(
        store::apply(&s.db, &token, "legacy", &old, None, t)
            .await
            .unwrap()
            .account
            .positions
            .yes,
        80
    );
    assert!(store::apply(
        &s.db,
        &token,
        "legacy",
        &order(Outcome::Yes, 42, 1),
        None,
        t
    )
    .await
    .is_err());
    assert_eq!(count(&s).await, 0);
    store::apply(&s.db, &token, "new", &Action::Step, None, t)
        .await
        .unwrap();
    assert_eq!(count(&s).await, 1);
}

#[tokio::test]
async fn issued_cookie_preserves_mount_scope() {
    let f = crate::tests::DatabaseFile::new();
    let s = Arc::new(App {
        db: store::open(&f).await.unwrap(),
        origin: "https://localhost".into(),
        cookie_path: "/lineholt",
        practice_slot: Default::default(),
        assets: Default::default(),
    });
    let mut h = HeaderMap::new();
    h.insert("origin", s.origin.parse().unwrap());
    h.insert("content-type", "application/json".parse().unwrap());
    let r = crate::session(State(s), h, Ok(Bytes::from_static(b"{}")))
        .await
        .unwrap();
    let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap();
    assert!(cookie.contains("; Path=/lineholt;"));
    assert!(cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"));
}

#[tokio::test]
async fn stale_worker_disables_signing_but_keeps_unsigned_pending_in_original_domain() {
    let f = crate::tests::DatabaseFile::new();
    let s = app(&f).await;
    let (token, _) = browser(&s).await;
    configure(&s).await;
    sqlx::query("UPDATE tape_config SET heartbeat_at=unixepoch()-121")
        .execute(&s.db)
        .await
        .unwrap();
    let mut conn = s.db.acquire().await.unwrap();
    assert!(domain(&mut conn).await.is_err());
    let cfg = read::config(&mut conn).await.unwrap();
    assert_eq!(cfg["status"], "disconnected");
    drop(conn);
    store::apply(
        &s.db,
        &token,
        "pending",
        &order(Outcome::Yes, 42, 1),
        None,
        now(),
    )
    .await
    .unwrap();
    let chain: i64 = sqlx::query_scalar("SELECT chain_id FROM tape_fills")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(chain, 31337);
}

#[tokio::test]
async fn startup_deployment_pin_keeps_unsigned_orders_in_domain_and_never_enables_wallet_by_itself()
{
    let f = crate::tests::DatabaseFile::new();
    let s = app(&f).await;
    let (token, _) = browser(&s).await;
    let id = || Some("421614".to_string());
    let addr = || Some(hexword([7; 20]));
    assert!(configure_live(&s.db, Some("1".into()), addr())
        .await
        .is_err());
    configure_live(&s.db, id(), addr()).await.unwrap();
    configure_live(&s.db, id(), addr()).await.unwrap();
    assert!(configure_live(&s.db, id(), Some(hexword([9; 20])))
        .await
        .is_err());
    let mut conn = s.db.acquire().await.unwrap();
    assert!(domain(&mut conn).await.is_err());
    drop(conn);
    store::apply(
        &s.db,
        &token,
        "startup",
        &order(Outcome::Yes, 42, 1),
        None,
        now(),
    )
    .await
    .unwrap();
    let chain: i64 = sqlx::query_scalar("SELECT chain_id FROM tape_fills")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(chain, 421614);
}
#[tokio::test]
async fn quiet_practice_settles_without_printing_unobserved_history() {
    let f = crate::tests::DatabaseFile::new();
    let s = app(&f).await;
    let t = crate::practice::HOUR * 1000;
    crate::practice::settle_due(&s.db, t).await.unwrap();
    assert_eq!(count(&s).await, 0);
    crate::practice::observe(&s, t).await.unwrap();
    let initial = count(&s).await;
    assert!(initial > 0);
    crate::practice::observe(&s, t + 1).await.unwrap();
    assert_eq!(count(&s).await, initial);
    crate::practice::settle_due(&s.db, t + 3 * crate::practice::HOUR)
        .await
        .unwrap();
    assert_eq!(count(&s).await, initial);
    let settled: i64 = sqlx::query_scalar("SELECT count(*) FROM community_rooms WHERE settled=1")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(settled, 1);
    let resumed = t + 5 * crate::practice::HOUR + 11;
    crate::practice::observe(&s, resumed).await.unwrap();
    let times: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT created_at FROM tape_fills ORDER BY created_at")
            .fetch_all(&s.db)
            .await
            .unwrap();
    assert_eq!(times, vec![t, resumed]);
}
