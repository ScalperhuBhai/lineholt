# Architecture

The Rust executable serves the browser bundle and JSON API on one origin. The browser opens a local paper session. Each write includes a request ID. SQLite transactions coordinate balances, open orders, fills and settlements. A named volume holds the database in Docker. A reset of the volume seeds a new independent pilot.

| Entry | Purpose |
| --- | --- |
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

Step 6 would commit a versioned rule, source digest, observation window, result and evidence reference. Independent tools could compare the retrieved bytes to that receipt. The chain cannot supply missing observations. [Roadmap](ROADMAP.md)
