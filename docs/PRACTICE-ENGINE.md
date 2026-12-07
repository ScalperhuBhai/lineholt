# Paper market engine

The featured Los Angeles seed desk starts each reviewer at a 40¢ bid and a 42¢ ask for Yes. Marketable limits execute against displayed liquidity. Excess quantity rests at its submitted price. A resting buy reserves credits, and a resting sell reserves shares. Cancellation releases the remainder. The LA settlement controls select explicitly fictional observations. Each reviewer has a separate book.

The Mesa exercise uses a separate wallet and exposes Yes, No and Void payout rehearsals. Its archived evidence supports Void for the full-day window. User-created community events share a book across sessions. A reviewer can publish a market, inspect another session’s book and follow its rules to settlement. Community and featured balances are distinct.

The engine also runs an hourly shared practice series. Two automated paper desks refresh quotes and trade every four seconds. Matching uses price and arrival order. Each chart point represents a fill. An hourly round commits to a seed before revealing the simulated result. The book, trades and participant balances persist in SQLite. `GET /api/practice` returns the public snapshot and its round ID. Requests use the returned ID under `/api/events/` to trade the corresponding book.

All values are integers. One paper credit equals 100 paper cents. Cash, shares and reservations must reconcile across partial fills, retries and cancellations. The deterministic randomized test interleaves 1,800 orders and cancellations, checking conservation at every step. [Implementation](../src/community_book.rs) · [HTTP smoke test](../tests/smoke.py)
