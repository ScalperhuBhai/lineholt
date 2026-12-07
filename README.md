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

## Live on Arbitrum Sepolia

Two paper settlements are recorded on **Arbitrum Sepolia (testnet), chain ID 421614**. The contract stores the outcome, zone and perimeter digests, evidence digest, and settlement time under a unique market ID. Sourcify found an exact match for both the creation and runtime bytecode. [Contract on Arbiscan](https://sepolia.arbiscan.io/address/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) · [Deployment transaction](https://sepolia.arbiscan.io/tx/0x3834d39f2b9a4ac626fcddac3471736d01eaec9eab258e78fa4fb58ecf47e926) · [Verified Solidity source](https://repo.sourcify.dev/421614/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F)

**Contract** `0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F`

| Paper settlement | Evidence committed | Transaction |
| --- | --- | --- |
| Mesa historical replay · **Void** | One archived WFIGS perimeter overlapped 0.9014 ha. The rest of the observation window is incomplete. [Evidence](receipts/mesa-void/evidence.json) | [View Mesa receipt](https://sepolia.arbiscan.io/tx/0xb63fd8e271f0025f362377b407a3a6fb5fc22d4a02966c515cebb95898fbbafa) |
| Los Angeles fictional rehearsal · **Yes** | The selected scenario specified 120 acres against a 100-acre threshold. Two availability records document the missing geometry. [Evidence](receipts/los-angeles-yes/evidence.json) | [View Los Angeles receipt](https://sepolia.arbiscan.io/tx/0x496d295dc74fcc7e3ba25bea85e314860f3b9c94f821e4515de9418a553b732c) |

Run this from the checkout to hash the evidence, reconcile both paper payouts and compare every stored field against the published receipts. It requires Python 3 and a network connection. No wallet or key is needed. For the offline evidence check, run `python3 tests/verify_receipts.py` alone.

```sh
python3 tests/verify_receipts.py --rpc-url https://sepolia-rollup.arbitrum.io/rpc --contract 0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F
```

The Docker terminal settles each new practice session locally. Publishing the two captured sessions was a separate recorder action. The receipt gives independent reviewers a fixed record to compare with the evidence. A complete observation history and independent review are still needed for broader use. Arbitrum One and Robinhood Chain (Arbitrum Orbit) are future targets. [Receipt format and bytes](receipts/README.md) · [Machine-readable deployment](receipts/arbitrum-sepolia.json)

## Architecture

```mermaid
flowchart LR
  Browser["Browser · bundled desk and map"] --> Engine["Rust paper engine"]
  Engine --> DB[("SQLite · balances, books, bids")]
  Bundle["Archived WFIGS polygon + fixed zone"] --> Verify["Local hash and overlap checks"]
  Verify --> Browser
  Engine --> Capture["Two captured paper settlements"]
  Verify --> Capture
  Capture -. recorder publishes .-> Receipt["Arbitrum Sepolia · receipt registry"]
```

[Architecture and API](docs/ARCHITECTURE.md) · [Practice engine](docs/PRACTICE-ENGINE.md)

## Tested

The original pilot passed **11 Rust tests**, including a deterministic **1,800-operation conservation test**. The measured public build passed 20 Rust tests, including the independent Los Angeles book, persistence and capacity-profile checks. Run `cargo test --locked` for the current tests. With Docker running, `python3 tests/smoke.py --restart` exercises the public HTTP API, independently recalculates the archived overlap, and checks state across a restart.

A fresh public clone passed the trade, broker, settlement and evidence tour on native Linux AMD64. The same tour passed with networking disabled after the build and on an emulated Linux ARM64 image. Nine Solidity tests passed, including 512 fuzz cases. [Verification record](docs/VERIFICATION.md)

**100,000 simulated trading sessions completed 611,000 application requests with zero failures.** Peak concurrency reached 400 active sessions and 32 in-flight HTTP requests. The paper engine recorded 25,000 peer executions, 50,000 seed-desk executions and 10,000 broker bids. Request latency was 44.6 ms at p95. Opening and closing paper credits reconciled to the cent. [Measured ramp, machines and reproduction steps](docs/LOAD-TEST-100K.md) · [Raw summary JSON](docs/load-test-100k-summary.json)

**Peak concurrency test.** 10,000 simulated traders stayed active for a common 60 seconds at one scheduled operation per visitor every five seconds. The hold had 0.000% slot errors and 20.3 ms request p95 (21.5 ms from scheduled time). Up to 124 HTTP requests overlapped. [Measured ramp and reproduction steps](docs/LOAD-TEST-100K.md#peak-concurrent-simulated-sessions) · [Raw peak summary](docs/peak-concurrency-summary.json)

The original **synthetic 100-session load exercise** completed **902/902 requests** with **637 ms p95** latency. That measures an automated pilot workload. It provides no count of human users.

For 100k–1M registered accounts, a **design estimate** of 5% visiting in a peak hour and 12 asset reads each gives about 17–167 reads/s. If 10% of those visitors make two orders, average demand is 0.28–2.8 orders/s. The upper-end tenfold burst target is 28 orders/s. The measured workload used 1,000 separate books. Capacity for a million registered accounts or a single heavily traded book remains unmeasured. [Assumptions and test plan](docs/ARCHITECTURE.md#capacity-model)

## Roadmap and team

| Step | Deliverable | Status |
| --- | --- | --- |
| 1 | Product requirements, event rules and source receipt | Done |
| 2 | Rust matching, paper accounting and placement arithmetic | Done |
| 3 | Desktop and mobile terminal with a seeded book and archived map | Done |
| 4 | Working public paper pilot | Done |
| 5 | Broker validation on 20 cases with two independent desks | Planned |
| 6 | Independent evidence replay and Arbitrum settlement receipts | Two Sepolia receipts live. Full observation history and independent review pending. |
| 7 | Licensed counterparties, committed capital and funded products | Planned |

**Team:** Shreshtha Kumar, Yash Kumar. **Contact:** labs@vixitai.com. [Roadmap and acceptance criteria](docs/ROADMAP.md)

## Disclaimer

This is a paper demo. Practice credits have no cash value. The placement is fictional, no insurance is bound, and nothing here is an offer to trade for real money or obtain insurance.
