# Architecture

The Rust executable serves the browser bundle and JSON API on one origin. The browser opens a local paper session. Each write includes a request ID. SQLite transactions coordinate balances, open orders, fills and settlements. A named volume holds the database in Docker. A reset of the volume seeds a new independent pilot.

| Entry | Purpose |
| --- | --- |
| `GET /` | Landing page (`web/welcome.html` and `web/welcome/`), the same page served at vixitai.com/lineholt. |
| `GET /terminal/` | Trading terminal: market, broker placement, evidence, event catalog, trade tape and paper portfolio. |
| `GET /explorer/` | Chain explorer. Reads TradeTape and the settlement registry directly from public RPCs, labels fill sources through `/api/tape` and verifies Merkle roots in the browser. With a local engine bound to Anvil (chain 31337) it reads that chain instead. |
| `GET /api/tape`, `GET /api/tape/{fillId}` | Publication status, recent fills with their source and anchor, and the Merkle path for one fill. |
| `GET /healthz` | Service and database readiness. |
| `POST /api/session` | Establish or resume the browser’s local paper session. |
| `GET /api/featured/rules` | Public Los Angeles scenario, seed desk and payout rule. |
| `GET /api/featured`, `POST /api/featured/action` | Review and modify the session’s LA book. |
| `GET /api/state`, `POST /api/action` | Mesa historical rehearsal and the fictional broker placement. |
| `/api/events` | Publish and browse shared paper markets. |
| `GET /api/practice` | Snapshot of the hourly practice round. |
| `GET /geography/evidence.json` | Archived observation, rule threshold and Mesa disposition. |
| `GET /geography/receipt.json` | Original source query, capture time and archived response digest. |

The browser hashes the included zone and perimeter files. The independent Python smoke test projects the source polygon into California Albers, verifies containment within the zone, and calculates the overlap in square metres. One archived observation leaves the complete event window unresolved. The exercise therefore settles Void. [Evidence sources](../web/geography/sources.txt) · [Smoke test](../tests/smoke.py)

## Capacity model

The reported baseline is a **synthetic** 100-session pilot exercise, with 902 of 902 requests succeeding and p95 latency of 637 ms. The scenario exercised a single host. Registered accounts, concurrent clients and order throughput are separate units.

| Design estimate | 100k registered accounts | 1M registered accounts |
| --- | ---: | ---: |
| Peak-hour visits at 5% | 5,000 | 50,000 |
| Asset reads/s at 12 reads per visit | 16.7 | 166.7 |
| Orders/s if 10% of visitors submit two orders | 0.28 | 2.78 |
| Tenfold order burst for a test | 2.8/s | 27.8/s |

Before raising the cap, benchmark queue age, tail latency, retries, saturation, collateral reconciliation and recovery. A possible larger design uses cached public reads, one ordered writer per market, a replicated event journal and independently stored evidence. These are proposed designs and targets. This export runs a single SQLite-backed service.

## Settlement receipts

The Docker app writes settlements to its local SQLite ledger and operates offline. For each of the two published captures, an operator collected the actual engine response and source bytes, calculated their SHA-256 digests and submitted the resulting tuple to the Arbitrum Sepolia registry. The recorder address is fixed at deployment. Each market ID accepts one tuple. A separate verifier can retrieve it, hash the evidence and reconcile the payout without access to the recorder. The archived Mesa observation covers part of the window. The Los Angeles fixture supplies a scenario and explicit geometry availability records. [Registry source](../contracts/src/LineholtReceipts.sol) · [Reproduce the receipt checks](../receipts/README.md)


## Local capacity profiles

The default `demo` profile retains up to 2,000 active sessions, admits 120 new sessions per rolling minute and holds 384 user-created rooms. A dedicated installation can select `LINEHOLT_CAPACITY=extended` before starting Compose. Its ceilings are 120,000 retained sessions, 20,000 admissions per rolling minute and 1,200 user-created rooms. The SQLite page limit is 65,536 in the default profile and 4,194,304 in the extended profile. These are admission and storage limits. Sustainable throughput and simultaneous users require measurement. Both profiles apply the same order, collateral, participant, per-account action and idempotency checks.

## Wallet orders and execution receipts

The engine validates an EIP-712 order before matching. The signature binds the market, side, outcome, limit, size, nonce, expiry, chain ID and tape address. A unique nonce prevents a signed order from executing twice. Matching, credit movements and fill insertion commit in the same SQLite transaction. Each pseudonymous participant tag uses a secret installation salt. The public API supplies the original wallet evidence for a signed maker or taker.

A separate publisher reads committed fills so network latency and signing never sit in the order path. It keeps one in-flight journal and a contiguous sequence for each market and deployment. It reserves its fee ceiling before submission and checks the actual receipt, logs and block before recording confirmation. An observed practice round may generate automated fills. The tape labels these separately from visitor trades. `LINEHOLT_PRACTICE_CADENCE` (seconds, 60 to 86,400) makes the engine run the automated desk itself, `LINEHOLT_PRACTICE_BURST` ticks (default 2) ten minutes past each cadence boundary. Visitor requests then only read the round, so automated on-chain volume is fixed and does not depend on traffic. The Arbitrum Sepolia deployment uses 7,200 seconds and 2 ticks. Unset, a viewer's request advances the round every four seconds, which is how the Docker tour behaves. A local offline fill keeps its original local domain.

The browser validates the selected leaf against the receipt and Merkle root. The Python verifier checks every fill against the batch calldata, the canonical transaction block and the authorized recorder. With a wallet witness it also recomputes the typed digest and calls the EVM recovery precompile. [Wire format and operator settings](../contracts/tape/README.md) · [Verifier](../tests/verify_trades.py)
