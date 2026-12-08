use crate::tape::{Authorization, Matched};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Yes,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResultFixture {
    Yes,
    No,
    Void,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Self::Yes => "Yes",
            Self::No => "No",
        }
    }
    pub(crate) fn price(self, yes_price: i64) -> i64 {
        match self {
            Self::Yes => yes_price,
            Self::No => 100 - yes_price,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Order {
        side: Side,
        outcome: Outcome,
        price: i64,
        quantity: i64,
    },
    Cancel {
        order_id: i64,
    },
    Step,
    Replay {
        result: ResultFixture,
    },
    Bid {
        amount: i64,
        rate_bps: i64,
    },
    Withdraw,
    Reset,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Shares {
    pub yes: i64,
    pub no: i64,
}

impl Shares {
    pub(crate) fn get(&self, outcome: Outcome) -> i64 {
        match outcome {
            Outcome::Yes => self.yes,
            Outcome::No => self.no,
        }
    }
    pub(crate) fn add(&mut self, outcome: Outcome, amount: i64) {
        match outcome {
            Outcome::Yes => self.yes += amount,
            Outcome::No => self.no += amount,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub available: i64,
    pub reserved: i64,
    pub positions: Shares,
    pub reserved_positions: Shares,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TradePoint {
    pub at: i64,
    pub price: i64,
    pub quantity: i64,
}
pub fn append_trade(chart: &mut Vec<TradePoint>, point: TradePoint) {
    chart.push(point);
    if chart.len() > 512 {
        chart.drain(..chart.len() - 512);
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Level {
    pub price: i64,
    pub quantity: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Depth {
    pub bids: Vec<Level>,
    pub asks: Vec<Level>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Book {
    pub yes: Depth,
    pub no: Depth,
}

impl Book {
    fn seed() -> Self {
        let levels = |v: &[(i64, i64)]| {
            v.iter()
                .map(|&(price, quantity)| Level { price, quantity })
                .collect()
        };
        let mut book = Self {
            yes: Depth {
                bids: levels(&[(40, 120), (39, 160), (38, 210), (37, 300), (36, 440)]),
                asks: levels(&[(42, 80), (43, 140), (44, 190), (45, 280), (46, 360)]),
            },
            no: Depth::default(),
        };
        book.mirror();
        book
    }
    pub(crate) fn mirror(&mut self) {
        let complement = |v: &[Level]| {
            v.iter()
                .map(|l| Level {
                    price: 100 - l.price,
                    quantity: l.quantity,
                })
                .collect()
        };
        self.no = Depth {
            bids: complement(&self.yes.asks),
            asks: complement(&self.yes.bids),
        };
    }
    fn execute(
        &mut self,
        side: Side,
        outcome: Outcome,
        limit: i64,
        quantity: i64,
        can_rest: bool,
        now: i64,
    ) -> Result<(i64, i64, Vec<TradePoint>), &'static str> {
        // A Yes ask and a complementary No bid are the same liquidity.
        let levels = match (side, outcome) {
            (Side::Buy, Outcome::Yes) | (Side::Sell, Outcome::No) => &mut self.yes.asks,
            _ => &mut self.yes.bids,
        };
        let crosses = |level: &Level| {
            let p = outcome.price(level.price);
            match side {
                Side::Buy => p <= limit,
                Side::Sell => p >= limit,
            }
        };
        if !can_rest
            && quantity
                > levels
                    .iter()
                    .take_while(|l| crosses(l))
                    .map(|l| l.quantity)
                    .sum::<i64>()
        {
            return Err("Cancel an open order before adding another resting order.");
        }
        let mut filled = 0;
        let mut total = 0;
        let mut trades = Vec::new();
        for level in levels.iter_mut() {
            let price = outcome.price(level.price);
            if filled == quantity || !crosses(level) {
                break;
            }
            let taken = (quantity - filled).min(level.quantity);
            level.quantity -= taken;
            total += price * taken;
            filled += taken;
            trades.push(TradePoint {
                at: now,
                price: level.price,
                quantity: taken,
            });
        }
        levels.retain(|l| l.quantity > 0);
        self.mirror();
        Ok((filled, total, trades))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Market {
    pub status: String,
    pub result: Option<ResultFixture>,
    pub last_price: i64,
    #[serde(default)]
    pub chart: Vec<TradePoint>,
    pub book: Book,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization: Option<Authorization>,
    pub id: i64,
    pub side: Side,
    pub outcome: Outcome,
    pub price: i64,
    pub quantity: i64,
    pub remaining: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bid {
    pub desk: String,
    pub amount: i64,
    pub rate_bps: i64,
    pub premium: i64,
    pub own: bool,
}

impl Bid {
    fn new(desk: &str, amount: i64, rate_bps: i64, own: bool) -> Self {
        Self {
            desk: desk.into(),
            amount,
            rate_bps,
            premium: (amount * rate_bps + 5_000) / 10_000,
            own,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Placement {
    pub limit: i64,
    pub filled: i64,
    pub remaining: i64,
    pub premium: i64,
    pub bids: Vec<Bid>,
}

impl Placement {
    fn refresh(&mut self) {
        self.filled = self.bids.iter().map(|b| b.amount).sum();
        self.remaining = self.limit - self.filled;
        self.premium = self.bids.iter().map(|b| b.premium).sum();
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: i64,
    pub at: i64,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Terminal {
    #[serde(skip)]
    pub matches: Vec<Matched>,
    pub version: i64,
    pub account: Account,
    pub market: Market,
    pub orders: Vec<Order>,
    pub activity: Vec<Entry>,
    pub placement: Placement,
}

impl Terminal {
    pub fn new() -> Self {
        let mut placement = Placement {
            limit: 1_000_000,
            filled: 0,
            remaining: 0,
            premium: 0,
            bids: vec![
                Bid::new("Summit Underwriting", 200_000, 300, false),
                Bid::new("Pacific Capacity", 500_000, 320, false),
            ],
        };
        placement.refresh();
        Self {
            matches: vec![],
            version: 1,
            account: Account {
                available: 1_000_000,
                reserved: 0,
                positions: Shares::default(),
                reserved_positions: Shares::default(),
            },
            market: Market {
                status: "open".into(),
                result: None,
                last_price: 41,
                chart: Vec::new(),
                book: Book::seed(),
            },
            orders: vec![],
            activity: vec![],
            placement,
        }
    }

    #[cfg(test)]
    pub fn apply(&mut self, a: &Action, now: i64) -> Result<(), &'static str> {
        self.apply_authorized(a, now, None)
    }
    pub fn apply_authorized(
        &mut self,
        a: &Action,
        now: i64,
        auth: Option<Authorization>,
    ) -> Result<(), &'static str> {
        if !matches!(a, Action::Cancel { .. })
            && self.orders.iter().any(|o| {
                o.authorization
                    .as_ref()
                    .is_some_and(|v| v.expiry <= now as u64)
            })
        {
            for order in std::mem::take(&mut self.orders) {
                if order
                    .authorization
                    .as_ref()
                    .is_some_and(|v| v.expiry <= now as u64)
                {
                    self.release(&order)
                } else {
                    self.orders.push(order)
                }
            }
        }
        let (kind, text) = match *a {
            Action::Order {
                side,
                outcome,
                price,
                quantity,
            } => (
                "order",
                self.order(side, outcome, price, quantity, now, auth)?,
            ),
            Action::Cancel { order_id } => {
                let idx = self
                    .orders
                    .iter()
                    .position(|o| o.id == order_id)
                    .ok_or("Open order not found.")?;
                let order = self.orders.remove(idx);
                self.release(&order);
                (
                    "cancel",
                    format!(
                        "Cancelled {} remaining {} shares.",
                        order.remaining,
                        order.outcome.name()
                    ),
                )
            }
            Action::Step => ("fill", self.counterparty(now)?),
            Action::Replay { result } => ("settlement", self.settle(result)?),
            Action::Bid { amount, rate_bps } => {
                if !(1..=300_000).contains(&amount) || !(1..=10_000).contains(&rate_bps) {
                    return Err(
                        "Enter a line from 1 to 300,000 USD and a rate from 0.01% to 100%.",
                    );
                }
                self.placement.bids.retain(|b| !b.own);
                self.placement
                    .bids
                    .push(Bid::new("Your desk", amount, rate_bps, true));
                self.placement.refresh();
                (
                    "bid",
                    format!(
                        "Recorded a paper line of ${amount} at {}.{:02}%.",
                        rate_bps / 100,
                        rate_bps % 100
                    ),
                )
            }
            Action::Withdraw => {
                if !self.placement.bids.iter().any(|b| b.own) {
                    return Err("There is no desk indication to withdraw.");
                }
                self.placement.bids.retain(|b| !b.own);
                self.placement.refresh();
                ("withdraw", "Withdrew your paper line.".into())
            }
            Action::Reset => {
                let version = self.version;
                *self = Self::new();
                self.version = version;
                ("reset", "Reset this paper workspace.".into())
            }
        };
        self.version += 1;
        self.activity.insert(
            0,
            Entry {
                id: self.version,
                at: now,
                kind: kind.into(),
                text,
            },
        );
        self.activity.truncate(60);
        Ok(())
    }

    fn order(
        &mut self,
        side: Side,
        outcome: Outcome,
        price: i64,
        quantity: i64,
        now: i64,
        auth: Option<Authorization>,
    ) -> Result<String, &'static str> {
        if self.market.result.is_some() {
            return Err("This replay has settled. Reset to open another paper session.");
        }
        if !(1..=99).contains(&price) || !(1..=10_000).contains(&quantity) {
            return Err("Use a limit of 1–99¢ and 1–10,000 whole shares.");
        }
        if side == Side::Buy && quantity * price > self.account.available {
            return Err("There are too few available paper credits for this limit.");
        }
        if side == Side::Sell
            && quantity
                > self.account.positions.get(outcome) - self.account.reserved_positions.get(outcome)
        {
            return Err("There are too few unreserved shares to sell.");
        }
        let (filled, total, trades) = self.market.book.execute(
            side,
            outcome,
            price,
            quantity,
            self.orders.len() < 40,
            now,
        )?;
        let remaining = quantity - filled;
        match side {
            Side::Buy => {
                self.account.available -= total + remaining * price;
                self.account.reserved += remaining * price;
                self.account.positions.add(outcome, filled);
            }
            Side::Sell => {
                self.account.available += total;
                self.account.positions.add(outcome, -filled);
                self.account.reserved_positions.add(outcome, remaining);
            }
        }
        for trade in trades {
            self.matches.push(Matched {
                outcome,
                side,
                price: outcome.price(trade.price),
                shares: trade.quantity,
                maker: "@seed".into(),
                taker: "@viewer".into(),
                maker_auth: None,
                taker_auth: auth.clone(),
            });
            self.market.last_price = trade.price;
            append_trade(&mut self.market.chart, trade);
        }
        if remaining > 0 {
            self.orders.push(Order {
                authorization: auth,
                id: self.version + 1,
                side,
                outcome,
                price,
                quantity,
                remaining,
            });
        }
        let verb = match side {
            Side::Buy => "Buy",
            Side::Sell => "Sell",
        };
        Ok(format!(
            "{verb} {} at {price}¢ limit. {filled} filled, {remaining} resting.",
            outcome.name()
        ))
    }

    fn release(&mut self, order: &Order) {
        match order.side {
            Side::Buy => {
                let value = order.remaining * order.price;
                self.account.available += value;
                self.account.reserved -= value;
            }
            Side::Sell => self
                .account
                .reserved_positions
                .add(order.outcome, -order.remaining),
        }
    }

    fn counterparty(&mut self, now: i64) -> Result<String, &'static str> {
        let order = self
            .orders
            .first_mut()
            .ok_or("Place a resting order before replaying a counterparty fill.")?;
        let filled = order.remaining.min(25);
        let total = filled * order.price;
        match order.side {
            Side::Buy => {
                self.account.reserved -= total;
                self.account.positions.add(order.outcome, filled);
            }
            Side::Sell => {
                self.account.available += total;
                self.account.positions.add(order.outcome, -filled);
                self.account.reserved_positions.add(order.outcome, -filled);
            }
        }
        self.market.last_price = order.outcome.price(order.price);
        append_trade(
            &mut self.market.chart,
            TradePoint {
                at: now,
                price: self.market.last_price,
                quantity: filled,
            },
        );
        self.matches.push(Matched {
            outcome: order.outcome,
            side: if order.side == Side::Buy {
                Side::Sell
            } else {
                Side::Buy
            },
            price: order.price,
            shares: filled,
            maker: "@viewer".into(),
            taker: "@scenario".into(),
            maker_auth: order.authorization.clone(),
            taker_auth: None,
        });
        order.remaining -= filled;
        let text = format!(
            "Scenario counterparty filled {filled} {} shares at {}¢.",
            order.outcome.name(),
            order.price
        );
        if order.remaining == 0 {
            self.orders.remove(0);
        }
        Ok(text)
    }

    fn settle(&mut self, result: ResultFixture) -> Result<String, &'static str> {
        if self.market.result.is_some() {
            return Err("This paper market already settled.");
        }
        for order in std::mem::take(&mut self.orders) {
            self.release(&order);
        }
        let p = &self.account.positions;
        let (label, payout) = match result {
            ResultFixture::Yes => ("Yes", 100 * p.yes),
            ResultFixture::No => ("No", 100 * p.no),
            ResultFixture::Void => ("Void", 50 * (p.yes + p.no)),
        };
        self.account.available += payout;
        self.account.positions = Shares::default();
        self.market.status = "settled".into();
        self.market.result = Some(result);
        self.market.book = Book::default();
        Ok(format!(
            "{label} scenario settled. {}.{:02} paper credits paid.",
            payout / 100,
            payout % 100
        ))
    }
}
