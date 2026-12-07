use super::*;
use engine::{
    Outcome::{No, Yes},
    ResultFixture,
    Side::{Buy, Sell},
};
/// Isolated scratch storage for database tests, including SQLite journals.
pub(crate) struct DatabaseFile(PathBuf);
impl DatabaseFile {
    pub(crate) fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("lineholt-test-{:032x}", rand::random::<u128>()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir.join("paper.sqlite3"))
    }
}
impl std::ops::Deref for DatabaseFile {
    type Target = std::path::Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Drop for DatabaseFile {
    fn drop(&mut self) {
        if let Some(directory) = self.0.parent() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn trade(side: engine::Side, outcome: engine::Outcome, price: i64, quantity: i64) -> Action {
    Action::Order {
        side,
        outcome,
        price,
        quantity,
    }
}
#[test]
fn buy_at_multiple_levels_and_cancel_resting_remainder() {
    let mut s = Terminal::new();
    s.apply(&trade(Buy, Yes, 43, 300), 5).unwrap();
    // 80 x 42 + 140 x 43 fills, 80 x 43 reserves.
    assert_eq!(s.account.available, 1_000_000 - 80 * 42 - 220 * 43);
    assert_eq!(s.account.reserved, 80 * 43);
    assert_eq!(s.account.positions.yes, 220);
    assert_eq!(s.market.book.yes.asks[0].price, 44);
    assert_eq!(s.market.book.no.bids[0].price, 56);
    let id = s.orders[0].id;
    s.apply(&Action::Step, 6).unwrap();
    assert_eq!(s.orders[0].remaining, 55);
    assert_eq!(s.account.positions.yes, 245);
    s.apply(&Action::Cancel { order_id: id }, 7).unwrap();
    assert_eq!(s.account.reserved, 0);
    assert_eq!(s.account.available, 1_000_000 - 80 * 42 - 165 * 43);
    assert!(s.orders.is_empty());
}
#[test]
fn share_reservations_and_replay_are_exact() {
    for (outcome, fixture, expected) in [
        (Yes, ResultFixture::Yes, 100),
        (Yes, ResultFixture::No, 0),
        (No, ResultFixture::Void, 50),
    ] {
        let mut s = Terminal::new();
        let ask = if outcome == Yes { 42 } else { 60 };
        s.apply(&trade(Buy, outcome, ask, 50), 10).unwrap();
        s.apply(&trade(Sell, outcome, 99, 40), 11).unwrap();
        assert!(s.apply(&trade(Sell, outcome, 99, 11), 11).is_err());
        s.apply(&Action::Step, 12).unwrap();
        s.apply(&trade(Buy, Yes, 1, 5), 13).unwrap();
        s.apply(&Action::Replay { result: fixture }, 14).unwrap();
        assert_eq!(
            s.account.available,
            1_000_000 - 50 * ask + 25 * 99 + 25 * expected
        );
        assert_eq!(s.account.reserved, 0);
        assert_eq!(
            s.account.reserved_positions.yes + s.account.reserved_positions.no,
            0
        );
        assert_eq!(s.account.positions.yes + s.account.positions.no, 0);
        assert!(s.orders.is_empty());
        assert!(s.apply(&Action::Replay { result: fixture }, 15).is_err());
        assert!(s.apply(&trade(Buy, Yes, 1, 5), 15).is_err());
    }
}
#[test]
fn limits_placement_and_reset_are_independent() {
    let mut s = Terminal::new();
    let prior = s.version;
    for a in [
        trade(Buy, Yes, 100, 100),
        trade(Buy, No, 10, 0),
        trade(Sell, Yes, 1, 1),
        Action::Bid {
            amount: 300_001,
            rate_bps: 350,
        },
    ] {
        assert!(s.apply(&a, 50).is_err());
        assert_eq!(s.version, prior);
    }
    s.apply(
        &Action::Bid {
            amount: 300_000,
            rate_bps: 350,
        },
        50,
    )
    .unwrap();
    assert_eq!((s.placement.remaining, s.placement.premium), (0, 32_500));
    s.apply(
        &Action::Bid {
            amount: 70_000,
            rate_bps: 300,
        },
        51,
    )
    .unwrap();
    assert_eq!(
        (s.placement.remaining, s.placement.premium),
        (230_000, 24_100)
    );
    s.apply(&Action::Withdraw, 52).unwrap();
    assert_eq!(
        (s.placement.remaining, s.placement.premium),
        (300_000, 22_000)
    );
    assert_eq!(s.account.available, 1_000_000);
    s.apply(&trade(Buy, No, 60, 20), 53).unwrap();
    let v = s.version;
    s.apply(&Action::Reset, 54).unwrap();
    assert_eq!(s.version, v + 1);
    assert_eq!(s.account.available, 1_000_000);
    assert_eq!(s.placement.bids.len(), 2);
}
#[tokio::test]
async fn retry_concurrency_isolation_expiry_and_reopen() {
    let path = DatabaseFile::new();
    let db = store::open(&path).await.unwrap();
    let (_, ta) = store::resume(&db, None, 1000).await.unwrap();
    let (_, tb) = store::resume(&db, None, 1000).await.unwrap();
    let (a, b) = (ta.unwrap(), tb.unwrap());
    assert_ne!(a, b);
    let order = trade(Buy, Yes, 42, 8);
    let (x, y) = tokio::join!(
        store::apply(&db, &a, "retry1", &order, Some(1), 1001),
        store::apply(&db, &a, "retry1", &order, Some(1), 1001)
    );
    assert_eq!(x.unwrap().account.positions.yes, 8);
    assert_eq!(y.unwrap().account.positions.yes, 8);
    assert_eq!(
        store::apply(&db, &a, "retry1", &Action::Reset, None, 1001)
            .await
            .err()
            .unwrap()
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        store::read(&db, &b, 1002)
            .await
            .unwrap()
            .account
            .positions
            .yes,
        0
    );
    let stale = store::apply(&db, &a, "stale-reset", &Action::Reset, Some(1), 1002)
        .await
        .unwrap_err();
    assert_eq!(stale.0, StatusCode::CONFLICT);
    assert_eq!(store::read(&db, &a, 1002).await.unwrap().version, 2);

    let left = Action::Bid {
        amount: 70_000,
        rate_bps: 310,
    };
    let right = Action::Bid {
        amount: 80_000,
        rate_bps: 320,
    };
    let (left, right) = tokio::join!(
        store::apply(&db, &a, "left-tab", &left, Some(2), 1002),
        store::apply(&db, &a, "right-tab", &right, Some(2), 1002),
    );
    let (accepted, rejected) = match (left, right) {
        (Ok(state), Err(error)) | (Err(error), Ok(state)) => (state, error),
        _ => panic!("Exactly one concurrent edit at the same reviewed version must succeed"),
    };
    assert_eq!((accepted.version, rejected.0), (3, StatusCode::CONFLICT));
    db.close().await;
    let reopened = store::open(&path).await.unwrap();
    assert_eq!(
        store::read(&reopened, &a, 1003)
            .await
            .unwrap()
            .account
            .positions
            .yes,
        8
    );
    store::apply(&reopened, &a, "reset", &Action::Reset, None, 1003)
        .await
        .unwrap();
    assert_eq!(
        store::apply(&reopened, &a, "retry1", &order, Some(1), 1004)
            .await
            .unwrap()
            .account
            .positions
            .yes,
        0
    );
    assert_eq!(
        store::read(&reopened, &a, 1000 + store::SESSION_SECONDS)
            .await
            .err()
            .unwrap()
            .0,
        StatusCode::UNAUTHORIZED
    );
    reopened.close().await;
}

#[test]
fn sales_consume_the_same_underlying_depth_as_complementary_buys() {
    let mut s = Terminal::new();
    s.apply(&trade(Buy, No, 60, 10), 1).unwrap();
    assert_eq!(s.market.book.yes.bids[0].quantity, 110);
    s.apply(&trade(Sell, No, 58, 5), 2).unwrap();
    assert_eq!(s.market.book.yes.asks[0].quantity, 75);
    assert_eq!(s.market.book.no.bids[0].quantity, 75);
    assert_eq!(s.account.available, 1_000_000 - 600 + 290);
    assert_eq!(s.account.positions.no, 5);
    assert_eq!(s.market.last_price, 42);
}

#[test]
fn wrong_cookie_shape_is_ignored_and_session_keys_are_random_width() {
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        "other=1; lineholt_session=old".parse().unwrap(),
    );
    assert_eq!(cookie(&h), None);
    let sample = "a".repeat(64);
    h.insert(
        header::COOKIE,
        format!("other=1; lineholt_session={sample}")
            .parse()
            .unwrap(),
    );
    assert_eq!(cookie(&h), Some(sample.as_str()));
}

#[test]
fn resting_order_limit_still_allows_immediate_fills() {
    let mut s = Terminal::new();
    for now in 0..40 {
        s.apply(&trade(Buy, Yes, 5, 1), now).unwrap();
    }
    let before = serde_json::to_value(&s).unwrap();
    assert!(s.apply(&trade(Buy, Yes, 42, 81), 41).is_err());
    assert_eq!(serde_json::to_value(&s).unwrap(), before);
    s.apply(&trade(Buy, Yes, 42, 80), 42).unwrap();
    s.apply(&trade(Sell, Yes, 40, 80), 43).unwrap();
    assert_eq!(s.orders.len(), 40);
    assert_eq!(s.account.reserved, 200);
    assert_eq!(s.account.available, 1_000_000 - 200 - 160);
    assert_eq!(s.account.positions.yes, 0);
}
