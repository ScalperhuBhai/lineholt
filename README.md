# One bid closes a $300,000 gap on a $1 million coverage request — try it in 60 seconds.

**Lineholt is a paper demo.** Sit at an underwriting desk, trade a wildfire event, or verify a settlement against an archived fire perimeter. Every credit is worthless practice money. The California dwelling and its coverage request are fictional.

![CI workflow pending](https://img.shields.io/badge/CI-workflow%20pending-lightgrey) [![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Live paper pilot](https://vixitai.com/lineholt/) · [Hosted trading terminal](https://vixitai.com/lineholt/terminal/) · [Reviewer tour](docs/REVIEWER-TOUR.md)

## Inside the local demo

These screenshots come from independent desktop and phone sessions in the Docker build. Select a thumbnail for the full image.

| Screen | Desktop | Phone |
| --- | --- | --- |
| Los Angeles trade · 80 shares filled, 20 resting | [<img src="docs/images/trading-desktop.png" alt="Desktop trading screen with a partial fill" width="350">](docs/images/trading-desktop.png) | [<img src="docs/images/trading-phone.png" alt="Phone trading screen" width="82">](docs/images/trading-phone.png) |
| Broker placement · $1 million fully indicated | [<img src="docs/images/placement-desktop.png" alt="Completed fictional coverage placement" width="350">](docs/images/placement-desktop.png) | [<img src="docs/images/placement-phone.png" alt="Phone placement desk" width="82">](docs/images/placement-phone.png) |
| Mesa settlement · verified evidence and Void replay | [<img src="docs/images/evidence-desktop.png" alt="Archived footprint and Void disposition" width="350">](docs/images/evidence-desktop.png) | [<img src="docs/images/evidence-phone.png" alt="Phone settlement and evidence screen" width="82">](docs/images/evidence-phone.png) |

## Quickstart

With Git and Docker Compose v2 installed, paste this command:

```sh
git clone https://github.com/ScalperhuBhai/lineholt.git && cd lineholt && docker compose up
```

Open **[localhost:8080](http://localhost:8080)**. The first build downloads Rust dependencies and base images. After the build, the demo runs offline. It seeds the book and local evidence automatically. You need no account, wallet, API key or faucet. The 60-second bid starts when the desk opens.

### Three-minute reviewer tour

1. **Trade.** In the Los Angeles rehearsal, buy **100 Yes at 42¢**. The seed desk sells you 80. Cancel the remaining 20, then sell 10 Yes at 40¢. On a fresh book, the 20 resting shares reserved 8.40 credits until cancellation.
2. **Fill the broker’s gap.** Open **Broker placement**. Add **$300,000 at 3.50%**. Two earlier desks indicated $700,000. The result is **$1 million fully indicated and $32,500 per year** before taxes and fees.
3. **Settle and check.** Rehearse a Los Angeles outcome using its fictional observations. Open **Evidence** for the separate Mesa case. Verify the archived perimeter and zone hashes. Mesa recorded 0.9014 hectares against a one-hectare threshold, with incomplete observations. Apply **Void**. Each side pays 50 paper cents per share.
4. **Write a market.** Select **Create event**, enter a Yes/No question, a future close time, evidence and a resolution rule. Open it from the catalog. A second browser profile can visit the same shared market with its own paper balance.

After updating an existing checkout, use `docker compose up --build` to rebuild the image. The named volume keeps state across `docker compose down` and `docker compose up`. To erase this checkout’s demo data and reseed, run `docker compose down -v`, then `docker compose up`. [Click-by-click instructions](docs/REVIEWER-TOUR.md)

**Without Docker:** Install a current stable Rust toolchain, a C compiler and standard build tools. From the checkout root run `cargo run --locked` and open the same localhost URL. The server serves the bundled `web/` directory and creates its database under `data/`. For subsequent disconnected builds with dependencies already cached, use `cargo run --locked --offline`.

## What Lineholt does

**Placement auction.** A broker brings the coverage gap. Underwriting desks indicate a share of the limit and an annual rate. The paper quote adds the cost of the allocated lines. The broker desk includes the seeded dwelling exercise. The engine also implements a requester-and-invitation workflow for competing paper desks. [Coverage exchange](docs/COVERAGE-EXCHANGE.md)

**Mapped event markets.** A trader buys or sells an outcome under a published rule. A real archived NIFC WFIGS record supplies the Mesa footprint. The terminal ships the geometry, observation timestamp, source receipt and digests. Los Angeles is a separate fictional rehearsal so each reviewer gets a fresh book and can choose a settlement. [Product scope](docs/PRD.md) · [Archived receipt](web/geography/receipt.json)

## Why Arbitrum and Robinhood Chain

The planned receipt would let a third party check which rule, archived evidence digest and disposition were recorded. A receipt can identify the source bytes. Independent reviewers still need to judge whether observations covered the event window.

**Arbitrum settlement receipts: next (roadmap step 6), Arbitrum Sepolia first, then Arbitrum One; Robinhood Chain (Arbitrum Orbit) next with the same contracts.** Nothing is deployed on chain yet. The Docker demo uses SQLite and works without an RPC endpoint.

## Architecture

```mermaid
flowchart LR
  Browser["Browser · bundled desk and map"] --> Engine["Rust paper engine"]
  Engine --> DB[("SQLite · balances, books, bids")]
  Bundle["Archived WFIGS polygon + fixed zone"] --> Verify["Local hash and overlap checks"]
  Verify --> Browser
  Verify -. planned .-> Receipt["Step 6 · receipt contract"]
```

[Architecture and API](docs/ARCHITECTURE.md) · [Practice engine](docs/PRACTICE-ENGINE.md)

## Tested

The original pilot passed **11 Rust tests**, including a deterministic **1,800-operation conservation test**. The public export passes 19 Rust tests, including an independent Los Angeles book and persistence test. Run `cargo test --locked` for the current tests. With Docker running, `python3 tests/smoke.py --restart` exercises the public HTTP API, independently recalculates the archived overlap, and checks state across a restart.

The original **synthetic 100-session load exercise** completed **902/902 requests** with **637 ms p95** latency. That measures an automated pilot workload. It provides no count of human users.

For 100k–1M registered accounts, a **design estimate** of 5% visiting in a peak hour and 12 asset reads each gives about 17–167 reads/s. If 10% of those visitors make two orders, average demand is 0.28–2.8 orders/s. The upper-end tenfold burst target is 28 orders/s. The single-host demo has no measured capacity at that scale. [Assumptions and test plan](docs/ARCHITECTURE.md#capacity-model)

## Roadmap and team

| Step | Deliverable | Status |
| --- | --- | --- |
| 1 | Product requirements, event rules and source receipt | Done |
| 2 | Rust matching, paper accounting and placement arithmetic | Done |
| 3 | Desktop and mobile terminal with a seeded book and archived map | Done |
| 4 | Working public paper pilot | Done |
| 5 | Broker validation on 20 cases with two independent desks | Planned |
| 6 | Independent evidence replay and Arbitrum settlement receipts | Planned |
| 7 | Licensed counterparties, committed capital and funded products | Planned |

**Team:** Shreshtha Kumar, Yash Kumar. **Contact:** labs@vixitai.com. [Roadmap and acceptance criteria](docs/ROADMAP.md)

## Disclaimer

This is a paper demo. Practice credits have no cash value. The placement is fictional, no insurance is bound, and nothing here is an offer to trade for real money or obtain insurance.
