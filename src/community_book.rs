use crate::engine::{append_trade, Book, Level, Outcome, ResultFixture, Shares, Side, TradePoint};
use crate::store::Error;
use crate::tape::{Authorization, Matched};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) mod simulation;
const HOUSE: &str = "@seed";
pub const VOID_DELAY: i64 = 48 * 60 * 60;

pub fn invalid(text: &'static str) -> Error {
    Error(StatusCode::UNPROCESSABLE_ENTITY, text)
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Cash {
    pub available: i64,
    pub reserved: i64,
}
#[derive(Default)]
pub struct Changes(pub BTreeMap<String, Cash>, pub Vec<Matched>);
#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitOrder {
    pub side: Side,
    pub outcome: Outcome,
    pub price: i64,
    pub quantity: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Position {
    owned: Shares,
    held: Shares,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    authorization: Option<Authorization>,
    pub id: i64,
    pub side: Side,
    pub outcome: Outcome,
    pub price: i64,
    pub quantity: i64,
    pub remaining: i64,
    owner: String,
}
impl Ticket {
    fn is_bid(&self) -> bool {
        matches!(
            (self.side, self.outcome),
            (Side::Buy, Outcome::Yes) | (Side::Sell, Outcome::No)
        )
    }
    fn yes(&self) -> i64 {
        self.outcome.price(self.price)
    }
    fn crosses(&self, other: &Self) -> bool {
        self.is_bid() != other.is_bid()
            && if self.is_bid() {
                self.yes() >= other.yes()
            } else {
                self.yes() <= other.yes()
            }
    }
    fn public(&self) -> Value {
        json!({"id":self.id,"side":self.side,"outcome":self.outcome,"price":self.price,"quantity":self.quantity,"remaining":self.remaining})
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub id: String,
    pub title: String,
    pub question: String,
    pub rules: String,
    pub source: String,
    pub created_at: i64,
    pub close_at: i64,
    pub creator: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Room {
    pub listing: Listing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub practice: Option<simulation::Round>,
    pub version: i64,
    pub result: Option<ResultFixture>,
    pub last_price: i64,
    pub volume: i64,
    pub chart: Vec<TradePoint>,
    orders: Vec<Ticket>,
    participants: BTreeMap<String, Position>,
    house: Cash,
    escrow: i64,
    next_id: i64,
}

impl Room {
    pub fn new(listing: Listing) -> Self {
        let mut room = Self {
            listing,
            practice: None,
            version: 1,
            result: None,
            last_price: 50,
            volume: 0,
            chart: vec![],
            orders: vec![],
            participants: BTreeMap::new(),
            house: Cash {
                available: 1_000_000,
                reserved: 0,
            },
            escrow: 500_000,
            next_id: 1,
        };
        room.participants.insert(
            HOUSE.into(),
            Position {
                owned: Shares {
                    yes: 5000,
                    no: 5000,
                },
                held: Shares::default(),
            },
        );
        for (side, levels) in [
            (
                Side::Buy,
                [(49, 100), (48, 150), (47, 200), (46, 250), (45, 300)],
            ),
            (
                Side::Sell,
                [(51, 100), (52, 150), (53, 200), (54, 250), (55, 300)],
            ),
        ] {
            for (price, quantity) in levels {
                let ticket = room.ticket(HOUSE, side, Outcome::Yes, price, quantity);
                room.next_id += 1;
                room.reserve(&ticket, &mut Changes::default());
                room.orders.push(ticket);
            }
        }
        room
    }
    fn ticket(
        &self,
        owner: &str,
        side: Side,
        outcome: Outcome,
        price: i64,
        quantity: i64,
    ) -> Ticket {
        Ticket {
            authorization: None,
            id: self.next_id,
            owner: owner.into(),
            side,
            outcome,
            price,
            quantity,
            remaining: quantity,
        }
    }
    pub fn status(&self, now: i64) -> &'static str {
        if self.result.is_some() {
            "settled"
        } else if now >= self.listing.close_at {
            "closed"
        } else {
            "open"
        }
    }
    pub fn meta(&self, viewer: &str, now: i64) -> Value {
        let mut m = serde_json::to_value(&self.listing).expect("listing serializes");
        if self.practice.is_some() {
            m["kind"] = json!("practice");
            m["creator"] = json!("Lineholt simulator");
        } else {
            m["creator"] = json!(format!("Community desk {}", &self.listing.creator[..6]));
        }
        m["isCreator"] = json!(viewer == self.listing.creator);
        m["status"] = json!(self.status(now));
        m["result"] = json!(self.result);
        m["lastPrice"] = json!(self.last_price);
        m["tradedShares"] = json!(self.volume);
        m
    }
    pub fn portfolio(&self, owner: &str) -> Option<Value> {
        let p = self.participants.get(owner)?;
        let mut open = 0;
        let mut reserved = 0;
        for order in self.orders.iter().filter(|o| o.owner == owner) {
            open += 1;
            if order.side == Side::Buy {
                reserved += order.price * order.remaining;
            }
        }
        if open == 0 && p.owned.yes == 0 && p.owned.no == 0 {
            return None;
        }
        Some(
            json!({"positions":p.owned,"reservedPositions":p.held,"openOrders":open,"reservedCash":reserved}),
        )
    }
    fn book(&self) -> Book {
        let (mut bids, mut asks) = (BTreeMap::<i64, i64>::new(), BTreeMap::<i64, i64>::new());
        for t in &self.orders {
            let levels = if t.is_bid() { &mut bids } else { &mut asks };
            *levels.entry(t.yes()).or_default() += t.remaining;
        }
        let mut b = Book::default();
        b.yes.bids = bids
            .into_iter()
            .rev()
            .map(|(price, quantity)| Level { price, quantity })
            .collect();
        b.yes.asks = asks
            .into_iter()
            .map(|(price, quantity)| Level { price, quantity })
            .collect();
        b.mirror();
        b
    }
    pub fn detail(&self, viewer: &str, wallet: &Cash, now: i64) -> Value {
        let empty = Position::default();
        let pos = self.participants.get(viewer).unwrap_or(&empty);
        let orders: Vec<_> = self
            .orders
            .iter()
            .filter(|t| t.owner == viewer)
            .map(Ticket::public)
            .collect();
        let mut detail = json!({"version":self.version,"meta":self.meta(viewer,now),"account":{"available":wallet.available,"reserved":wallet.reserved,"positions":pos.owned,"reservedPositions":pos.held},
            "market":{"status":self.status(now),"result":self.result,"lastPrice":self.last_price,"book":self.book()},"orders":orders,"chart":self.chart,"serverTime":now});
        if let Some(p) = &self.practice {
            detail["practice"] = p.receipt(self.result.is_some());
            detail["tape"] = json!(p.tape);
        }
        detail
    }
    fn cash(&mut self, owner: &str, available: i64, reserved: i64, c: &mut Changes) {
        let w = if owner == HOUSE {
            &mut self.house
        } else if owner == simulation::FLOW {
            &mut self
                .practice
                .as_mut()
                .expect("flow desk exists only in practice rounds")
                .flow
        } else {
            c.0.entry(owner.into()).or_default()
        };
        w.available += available;
        w.reserved += reserved;
    }
    fn reserve(&mut self, t: &Ticket, c: &mut Changes) {
        if t.side == Side::Buy {
            self.cash(&t.owner, -t.price * t.quantity, t.price * t.quantity, c);
        } else {
            self.cash(&t.owner, 0, 0, c);
            self.participants
                .entry(t.owner.clone())
                .or_default()
                .held
                .add(t.outcome, t.quantity);
        }
    }
    fn release(&mut self, t: &Ticket, c: &mut Changes) {
        if t.side == Side::Buy {
            self.cash(&t.owner, t.price * t.remaining, -t.price * t.remaining, c);
        } else {
            self.cash(&t.owner, 0, 0, c);
            self.participants
                .entry(t.owner.clone())
                .or_default()
                .held
                .add(t.outcome, -t.remaining);
        }
    }
    fn fill(&mut self, t: &Ticket, yes: i64, qty: i64, c: &mut Changes) {
        let price = t.outcome.price(yes);
        let p = self.participants.entry(t.owner.clone()).or_default();
        if t.side == Side::Buy {
            p.owned.add(t.outcome, qty);
            self.cash(&t.owner, (t.price - price) * qty, -t.price * qty, c);
        } else {
            p.held.add(t.outcome, -qty);
            p.owned.add(t.outcome, -qty);
            self.cash(&t.owner, price * qty, 0, c);
        }
    }
    pub fn trade(
        &mut self,
        owner: &str,
        order: LimitOrder,
        w: &Cash,
        now: i64,
        c: &mut Changes,
    ) -> Result<(), Error> {
        self.trade_authorized(owner, order, w, now, c, None)
    }
    pub fn trade_authorized(
        &mut self,
        owner: &str,
        order: LimitOrder,
        w: &Cash,
        now: i64,
        c: &mut Changes,
        auth: Option<Authorization>,
    ) -> Result<(), Error> {
        let released_before = c.0.get(owner).map_or(0, |v| v.available);
        let expired: Vec<_> = self
            .orders
            .iter()
            .filter(|o| {
                o.authorization
                    .as_ref()
                    .is_some_and(|a| a.expiry <= now as u64)
            })
            .map(|o| (o.owner.clone(), o.id))
            .collect();
        for (other, id) in expired {
            self.cancel(&other, id, c)?;
        }
        let released = c.0.get(owner).map_or(0, |v| v.available) - released_before;
        let LimitOrder {
            side,
            outcome,
            price,
            quantity: qty,
        } = order;
        if self.status(now) != "open" {
            return Err(invalid("This market has closed for trading."));
        }
        if !(1..=99).contains(&price) || !(1..=10_000).contains(&qty) {
            return Err(invalid("Use 1–99¢ and 1–10,000 whole shares."));
        }
        let seats = if self.practice.is_some() { 1002 } else { 201 };
        if !self.participants.contains_key(owner) && self.participants.len() >= seats {
            return Err(invalid("This market is at its participant limit."));
        }
        let empty = Position::default();
        let pos = self.participants.get(owner).unwrap_or(&empty);
        if side == Side::Buy && w.available + released < price * qty {
            return Err(invalid(
                "There are too few available community paper credits.",
            ));
        }
        if side == Side::Sell && qty > pos.owned.get(outcome) - pos.held.get(outcome) {
            return Err(invalid("There are too few available shares to sell."));
        }
        let mut taker = self.ticket(owner, side, outcome, price, qty);
        taker.authorization = auth;
        let mut matching = Vec::new();
        for (i, m) in self
            .orders
            .iter()
            .enumerate()
            .filter(|(_, m)| taker.crosses(m))
        {
            let priority = if taker.is_bid() { m.yes() } else { -m.yes() };
            matching.push((priority, m.id, i));
        }
        matching.sort_unstable();
        let mut left = qty;
        for &(_, _, i) in &matching {
            if left <= 0 {
                break;
            }
            let m = &self.orders[i];
            if m.owner == owner {
                return Err(invalid(
                    "Cancel the opposite order before trading with your own desk.",
                ));
            }
            left -= m.remaining;
        }
        // Leave room for the six automated quotes even if visitor orders occupy every available slot.
        let capacity = if self.practice.is_some() && owner != HOUSE && owner != simulation::FLOW {
            506
        } else {
            512
        };
        if left > 0
            && (self.orders.len() - matching.len() >= capacity
                || self.orders.iter().filter(|m| m.owner == owner).count() >= 40)
        {
            return Err(invalid("Cancel a resting order before posting another."));
        }
        self.next_id += 1;
        self.participants.entry(owner.to_owned()).or_default();
        self.reserve(&taker, c);
        for (_, _, i) in matching {
            if taker.remaining == 0 {
                break;
            }
            let maker = self.orders[i].clone();
            let filled = maker.remaining.min(taker.remaining);
            let yes = maker.yes();
            c.1.push(Matched {
                outcome: taker.outcome,
                side: taker.side,
                price: taker.outcome.price(yes),
                shares: filled,
                maker: maker.owner.clone(),
                taker: taker.owner.clone(),
                maker_auth: maker.authorization.clone(),
                taker_auth: taker.authorization.clone(),
            });
            self.fill(&maker, yes, filled, c);
            self.fill(&taker, yes, filled, c);
            if maker.side == taker.side {
                self.escrow += if maker.side == Side::Buy {
                    100 * filled
                } else {
                    -100 * filled
                };
            }
            self.volume += filled;
            self.last_price = yes;
            append_trade(
                &mut self.chart,
                TradePoint {
                    at: now,
                    price: yes,
                    quantity: filled,
                },
            );
            if let Some(round) = &mut self.practice {
                round.record(&maker, &taker, now, yes, filled);
            }
            self.orders[i].remaining -= filled;
            taker.remaining -= filled;
        }
        self.orders.retain(|t| t.remaining > 0);
        if taker.remaining > 0 {
            self.orders.push(taker);
        }
        Ok(())
    }
    pub fn cancel(&mut self, owner: &str, id: i64, c: &mut Changes) -> Result<(), Error> {
        let index = self
            .orders
            .iter()
            .position(|t| t.id == id && t.owner == owner)
            .ok_or(invalid("Your open order was not found."))?;
        let ticket = self.orders.remove(index);
        self.release(&ticket, c);
        Ok(())
    }
    pub fn settle(&mut self, result: ResultFixture, c: &mut Changes) -> Result<(), Error> {
        if self.result.is_some() {
            return Err(invalid("This event already settled."));
        }
        for t in std::mem::take(&mut self.orders) {
            self.release(&t, c);
        }
        for (owner, p) in std::mem::take(&mut self.participants) {
            let payout = match result {
                ResultFixture::Yes => 100 * p.owned.yes,
                ResultFixture::No => 100 * p.owned.no,
                ResultFixture::Void => 50 * (p.owned.yes + p.owned.no),
            };
            self.escrow -= payout;
            self.cash(&owner, payout, 0, c);
        }
        if self.escrow != 0 || self.house.reserved != 0 {
            return Err(Error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Paper settlement failed to reconcile.",
            ));
        }
        self.result = Some(result);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::StdRng, Rng, SeedableRng};
    fn check(room: &Room, wallets: &BTreeMap<String, Cash>, initial: i64) {
        let cash = wallets
            .values()
            .map(|w| w.available + w.reserved)
            .sum::<i64>()
            + room.house.available
            + room.house.reserved;
        assert_eq!(cash + room.escrow, initial);
        assert!(room.escrow >= 0);
        let mut complete = Shares::default();
        for (owner, position) in &room.participants {
            let mut reserved_cash = 0;
            let mut held = Shares::default();
            for ticket in room.orders.iter().filter(|t| &t.owner == owner) {
                if ticket.side == Side::Buy {
                    reserved_cash += ticket.remaining * ticket.price;
                } else {
                    held.add(ticket.outcome, ticket.remaining);
                }
            }
            assert_eq!((held.yes, held.no), (position.held.yes, position.held.no));
            assert!(position.owned.yes >= held.yes && position.owned.no >= held.no);
            let w = if owner == HOUSE {
                &room.house
            } else {
                &wallets[owner]
            };
            assert_eq!(w.reserved, reserved_cash);
            assert!(w.available >= 0 && w.reserved >= 0);
            complete.yes += position.owned.yes;
            complete.no += position.owned.no;
        }
        assert_eq!(complete.yes, complete.no);
        assert_eq!(complete.yes * 100, room.escrow);
    }
    fn apply(wallets: &mut BTreeMap<String, Cash>, changes: Changes) {
        for (desk, delta) in changes.0 {
            let w = wallets.get_mut(&desk).unwrap();
            w.available += delta.available;
            w.reserved += delta.reserved;
        }
    }
    #[test]
    fn interleaved_matches_and_cancellations_conserve_collateral_at_every_step() {
        let mut rng = StdRng::seed_from_u64(7618);
        let listing = Listing {
            id: "exercise".into(),
            title: "Test".into(),
            question: "Paper event?".into(),
            rules: "Paper scenario".into(),
            source: "https://localhost/evidence".into(),
            created_at: 0,
            close_at: 8000,
            creator: "desk000".into(),
        };
        let mut r = Room::new(listing);
        let mut wallets: BTreeMap<_, _> = (0..8)
            .map(|i| {
                (
                    format!("desk{i:03}"),
                    Cash {
                        available: 1_000_000,
                        reserved: 0,
                    },
                )
            })
            .collect();
        let initial = 9_500_000;
        for at in 0..1800 {
            let owner = format!("desk{:03}", rng.gen_range(0..8));
            let mut changes = Changes::default();
            if rng.gen_ratio(1, 8) {
                if let Some(id) = r.orders.iter().find(|o| o.owner == owner).map(|o| o.id) {
                    r.cancel(&owner, id, &mut changes).unwrap();
                }
            } else {
                let side = if rng.gen_bool(0.62) {
                    Side::Buy
                } else {
                    Side::Sell
                };
                let outcome = if rng.gen_bool(0.5) {
                    Outcome::Yes
                } else {
                    Outcome::No
                };
                let prior = (r.next_id, r.participants.len());
                let result = r.trade(
                    &owner,
                    LimitOrder {
                        side,
                        outcome,
                        price: rng.gen_range(42..=58),
                        quantity: rng.gen_range(1..=25),
                    },
                    &wallets[&owner],
                    at,
                    &mut changes,
                );
                if result.is_err() {
                    assert!(changes.0.is_empty());
                    assert_eq!(prior, (r.next_id, r.participants.len()));
                }
            }
            apply(&mut wallets, changes);
            check(&r, &wallets, initial);
        }
        assert!(r.volume > 2000);
        assert_eq!(r.chart.len(), 512);
        let saved = serde_json::to_vec(&r).unwrap();
        for outcome in [ResultFixture::Yes, ResultFixture::No, ResultFixture::Void] {
            let mut settled: Room = serde_json::from_slice(&saved).unwrap();
            let mut balances = wallets.clone();
            let mut changes = Changes::default();
            settled.settle(outcome, &mut changes).unwrap();
            apply(&mut balances, changes);
            assert!(settled.orders.is_empty());
            assert!(balances.values().all(|w| w.reserved == 0));
            check(&settled, &balances, initial);
        }
    }
}
