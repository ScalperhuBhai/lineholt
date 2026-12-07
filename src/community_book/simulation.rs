use super::*;
use crate::practice::{HOUR, TICK};
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) const FLOW: &str = "@flow";
const INITIAL_CASH: i64 = 500_000_000;
const INITIAL_PAIRS: i64 = 2_000_000;
const TAPE_LIMIT: usize = 96;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Print {
    id: i64,
    at: i64,
    price: i64,
    quantity: i64,
    maker: String,
    taker: String,
    side: Side,
    outcome: Outcome,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Round {
    seed: [u8; 32],
    commitment: String,
    fair: i64,
    slot: i64,
    pub(super) flow: Cash,
    pub updated_at: i64,
    prints: i64,
    pub tape: Vec<Print>,
}
impl Round {
    fn new(seed: [u8; 32], now: i64) -> Self {
        Self {
            seed,
            commitment: hex::encode(Sha256::digest(seed)),
            fair: 50,
            slot: -1,
            flow: Cash {
                available: INITIAL_CASH,
                reserved: 0,
            },
            updated_at: now,
            prints: 0,
            tape: Vec::new(),
        }
    }
    pub fn receipt(&self, settled: bool) -> Value {
        json!({"commitment":self.commitment,"reveal":settled.then(||hex::encode(self.seed)),
            "updatedAt":self.updated_at,"tickSeconds":TICK})
    }
    pub fn outcome(&self) -> ResultFixture {
        if self.seed[0].is_multiple_of(2) {
            ResultFixture::Yes
        } else {
            ResultFixture::No
        }
    }
    fn label(owner: &str) -> &'static str {
        match owner {
            HOUSE => "Quote desk",
            FLOW => "Flow desk",
            _ => "Visitor",
        }
    }
    pub(super) fn record(
        &mut self,
        maker: &Ticket,
        taker: &Ticket,
        at: i64,
        price: i64,
        quantity: i64,
    ) {
        self.prints += 1;
        if self.tape.len() == TAPE_LIMIT {
            self.tape.remove(0);
        }
        self.tape.push(Print {
            id: self.prints,
            at,
            price,
            quantity,
            maker: Self::label(&maker.owner).into(),
            taker: Self::label(&taker.owner).into(),
            side: taker.side,
            outcome: taker.outcome,
        });
    }
}

impl Room {
    pub fn new_round(id: String, start: i64, seed: [u8; 32]) -> Self {
        let listing=Listing{id,title:"Hourly practice market".into(),question:"Will the simulator select Yes this hour?".into(),
            rules:"One simulated round per UTC hour. At its first tick the simulator commits to SHA-256 of a random 32-byte seed. At close it reveals the seed in hex. An even first byte selects Yes and an odd first byte selects No. Winning shares redeem for 100¢; other shares redeem for 0¢.".into(),
            source:"/terminal/#practice".into(),created_at:start,close_at:start+HOUR,creator:"@practice".into()};
        let mut r = Self::new(listing);
        r.orders.clear();
        r.participants.clear();
        r.next_id = 1;
        r.house = Cash {
            available: INITIAL_CASH,
            reserved: 0,
        };
        r.practice = Some(Round::new(seed, start));
        for owner in [HOUSE, FLOW] {
            r.participants.insert(
                owner.into(),
                Position {
                    owned: Shares {
                        yes: INITIAL_PAIRS,
                        no: INITIAL_PAIRS,
                    },
                    held: Shares::default(),
                },
            );
        }
        r.escrow = 2 * INITIAL_PAIRS * 100;
        r
    }
    pub fn feed(&self, now: i64) -> Value {
        let p = self.practice.as_ref().expect("round feed");
        let mut book = self.book();
        for depth in [&mut book.yes, &mut book.no] {
            depth.bids.truncate(6);
            depth.asks.truncate(6);
        }
        let chart = &self.chart[self.chart.len().saturating_sub(64)..];
        let tape = &p.tape[p.tape.len().saturating_sub(16)..];
        json!({"id":self.listing.id,"kind":"practice","version":self.version,"lastPrice":self.last_price,
            "book":book,"chart":chart,"tape":tape,"tradedShares":self.volume,"updatedAt":p.updated_at,"serverTime":now,
            "roundStartsAt":self.listing.created_at,"roundEndsAt":self.listing.close_at,"tickSeconds":TICK,"commitment":p.commitment})
    }
    pub fn pulse(&mut self, now: i64, changes: &mut Changes) -> Result<bool, Error> {
        let slot = now.div_euclid(TICK);
        let p = self.practice.as_mut().expect("round pulse");
        if p.slot >= slot {
            return Ok(false);
        }
        let noise = Sha256::new()
            .chain_update(p.seed)
            .chain_update(slot.to_be_bytes())
            .finalize();
        // Mean reversion keeps the synthetic reference inside its finite price grid.
        let drift = (50 - p.fair) / 12;
        p.fair = (p.fair + drift + i64::from(noise[0] % 7) - 3).clamp(22, 78);
        let mid = p.fair;
        p.slot = slot;
        p.updated_at = now;
        // Withdraw only the robot's quotes. Every replacement competes with remaining visitor orders.
        let own: Vec<_> = self
            .orders
            .iter()
            .filter(|o| o.owner == HOUSE)
            .map(|o| o.id)
            .collect();
        for id in own {
            self.cancel(HOUSE, id, changes)?;
        }
        for level in 0..3 {
            let spread = 1 + 2 * level as i64;
            for (side, price, entropy) in [
                (Side::Buy, mid - spread, noise[1 + level]),
                (Side::Sell, mid + spread, noise[4 + level]),
            ] {
                let requested = 35 + level as i64 * 25 + i64::from(entropy % 76);
                let size = match side {
                    Side::Buy => requested.min(self.house.available / price),
                    Side::Sell => requested.min(
                        self.participants[HOUSE].owned.yes - self.participants[HOUSE].held.yes,
                    ),
                };
                if size > 0 {
                    let w = self.house.clone();
                    self.trade(
                        HOUSE,
                        LimitOrder {
                            side,
                            outcome: Outcome::Yes,
                            price,
                            quantity: size,
                        },
                        &w,
                        now,
                        changes,
                    )?;
                }
            }
        }
        // A separate funded desk takes existing best-priced liquidity. Size stays within that level.
        let book = self.book();
        let taking_buy = noise[7].is_multiple_of(2);
        let top = if taking_buy {
            book.yes.asks.first()
        } else {
            book.yes.bids.first()
        };
        if let Some(level) = top {
            let flow = self.practice.as_ref().expect("flow desk").flow.clone();
            let (side, capacity) = if taking_buy {
                (Side::Buy, flow.available / level.price)
            } else {
                let pos = &self.participants[FLOW];
                (Side::Sell, pos.owned.yes - pos.held.yes)
            };
            let size = (2 + i64::from(noise[8] % 13))
                .min(level.quantity)
                .min(capacity);
            if size > 0 {
                self.trade(
                    FLOW,
                    LimitOrder {
                        side,
                        outcome: Outcome::Yes,
                        price: level.price,
                        quantity: size,
                    },
                    &flow,
                    now,
                    changes,
                )?;
            }
        }
        self.version += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reconcile(room: &Room, customer: &Cash, expected: i64) {
        let flow = &room.practice.as_ref().unwrap().flow;
        let total = room.house.available
            + room.house.reserved
            + flow.available
            + flow.reserved
            + customer.available
            + customer.reserved
            + room.escrow;
        assert_eq!(total, expected);
        let mut yes = 0;
        let mut no = 0;
        for p in room.participants.values() {
            yes += p.owned.yes;
            no += p.owned.no;
            assert!(p.held.yes <= p.owned.yes && p.held.no <= p.owned.no);
        }
        assert_eq!(yes, no);
        assert_eq!(100 * yes, room.escrow);
        for cash in [&room.house, flow, customer] {
            assert!(cash.available >= 0 && cash.reserved >= 0);
        }
    }
    fn update(cash: &mut Cash, changes: Changes) {
        for (owner, delta) in changes.0 {
            assert_eq!(owner, "visitor");
            cash.available += delta.available;
            cash.reserved += delta.reserved;
        }
    }
    #[test]
    fn funded_agent_sides_conserve_value_for_a_full_hour_with_visitor_fills() {
        let mut room = Room::new_round("707261637469636500000001".into(), HOUR, [67; 32]);
        let mut cash = Cash {
            available: 1_000_000,
            reserved: 0,
        };
        let initial = 2 * INITIAL_CASH + 2 * INITIAL_PAIRS * 100 + cash.available;
        let mut prices = std::collections::BTreeSet::new();
        let mut visitor_made_market = false;
        for tick in 0..HOUR / TICK {
            let t = HOUR + tick * TICK;
            let mut changes = Changes::default();
            assert!(room.pulse(t, &mut changes).unwrap());
            update(&mut cash, changes);
            prices.insert(room.last_price);
            visitor_made_market |= room
                .practice
                .as_ref()
                .unwrap()
                .tape
                .last()
                .is_some_and(|print| print.maker == "Visitor");
            if tick % 5 == 0 {
                let remaining: Vec<_> = room
                    .orders
                    .iter()
                    .filter(|o| o.owner == "visitor")
                    .map(|o| o.id)
                    .collect();
                for id in remaining {
                    let mut cancelled = Changes::default();
                    room.cancel("visitor", id, &mut cancelled).unwrap();
                    update(&mut cash, cancelled);
                }
                let levels = room.book();
                let price = levels.yes.asks[0].price;
                let mut trade = Changes::default();
                room.trade(
                    "visitor",
                    LimitOrder {
                        side: Side::Buy,
                        outcome: Outcome::Yes,
                        price,
                        quantity: 1,
                    },
                    &cash,
                    t,
                    &mut trade,
                )
                .unwrap();
                update(&mut cash, trade);
                // Post at best and leave the robot or another order to take it.
                let mut ask = Changes::default();
                room.trade(
                    "visitor",
                    LimitOrder {
                        side: Side::Sell,
                        outcome: Outcome::Yes,
                        price,
                        quantity: 1,
                    },
                    &cash,
                    t,
                    &mut ask,
                )
                .unwrap();
                update(&mut cash, ask);
            }
            reconcile(&room, &cash, initial);
        }
        assert!(prices.len() > 12);
        assert!(room.volume > 1500);
        assert!(visitor_made_market);
        let result = room.practice.as_ref().unwrap().outcome();
        assert_eq!(result, ResultFixture::No);
        let mut changes = Changes::default();
        room.settle(result, &mut changes).unwrap();
        update(&mut cash, changes);
        reconcile(&room, &cash, initial);
        assert_eq!(cash.reserved, 0);
    }
}
