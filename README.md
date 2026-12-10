# Lineholt

**Lineholt is an exchange for insurance risk with a public trade tape on Arbitrum.** Open bids set the price of risk, the market Tim Draper publicly asked builders to create. A Rust engine matches paper orders in milliseconds, and every matched fill is batched to a source-verified contract on Arbitrum Sepolia, where anyone can recompute it in the browser. Start with the **$300,000** still open on a fictional California home. Quote that coverage yourself, or trade Yes and No shares on an insured event. [Draper’s original request](https://x.com/TimDraper/status/2123461596399940061)

![CI workflow pending](https://img.shields.io/badge/CI-workflow%20pending-lightgrey) [![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE) [![Arbitrum Sepolia trade tape](https://img.shields.io/badge/Arbitrum%20Sepolia-trade%20tape-165f54)](https://vixitai.com/lineholt/explorer/) [![Source verified](https://img.shields.io/badge/Sourcify-exact%20match-165f54)](https://repo.sourcify.dev/421614/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370)

**[Lineholt on Arbitrum · live explorer](https://vixitai.com/lineholt/explorer/)** · [Open the terminal](https://vixitai.com/lineholt/terminal/) · [Visit Lineholt](https://vixitai.com/lineholt/) · [Reviewer tour](docs/REVIEWER-TOUR.md) · [Arbitrum details](docs/ARBITRUM.md)

[![The live Lineholt explorer reading batches, fills and settlement receipts from Arbitrum Sepolia](docs/images/explorer-desktop.png)](https://vixitai.com/lineholt/explorer/)

## Trades on Arbitrum

The Rust engine matches paper orders. A separate, capped worker batches the committed fills and posts each batch to **TradeTape** on Arbitrum Sepolia: price, size, side, outcome, pseudonymous participant tags and a Merkle root per batch. A wallet-signed fill also commits to its signer and EIP-712 order digest. The [explorer](https://vixitai.com/lineholt/explorer/) reads the chain directly through public RPCs. **Verify** rebuilds the batch’s Merkle tree from the chain receipt in your browser.

<!-- chain-numbers -->
Read from Arbitrum Sepolia on 10 December 2026 at 20:55 UTC, through two independent public RPCs:

| On-chain fills | Batches | Markets | Wallet-signed fills | Test ETH spent on batches | Settlement receipts |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 6 | 4 | 3 | 1 | 0.00000744 | 2 |

Of the 6 fills, **3 came from the automated practice desk**, 2 from Lineholt’s own audit orders and 1 from a wallet-signed release test. No outside visitor has traded on the tape yet; each visitor order will appear as **Visitor order** on the explorer. The first batch was mined on 8 December 2026 at 11:10 UTC and the latest on 10 December 2026 at 20:10 UTC. The recorder holds 0.000888 test ETH, enough for 30 days at its hard daily cap. The automated practice desk trades every two hours, so the explorer always shows fresh batches. It is labelled **Automated desk** everywhere and never counted as a user.
<!-- /chain-numbers -->

| | Address | Source |
| --- | --- | --- |
| TradeTape | [`0xD700880dC7B159a81C7B0f081dF7660b6E5c7370`](https://sepolia.arbiscan.io/address/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370) | [Sourcify exact match](https://repo.sourcify.dev/421614/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370) · [contract and batch format](contracts/tape/README.md) |
| Settlement registry | [`0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F`](https://sepolia.arbiscan.io/address/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) | [Sourcify exact match](https://repo.sourcify.dev/421614/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) · [receipt format](receipts/README.md) |

**One wallet-signed paper trade.** In Lineholt’s December 8 release test, a browser wallet signed an order for one Yes share at 42¢ and the recorder posted the match in block **336007440**. Recover the signing address yourself with Python 3. [Inspect the fill](https://vixitai.com/lineholt/terminal/#tape/0xc93366a7248ea91316b4b10e59a12aea6b4e021132e19aa4a337a39dda434fc2) · [Batch on Arbiscan](https://sepolia.arbiscan.io/tx/0x4e23f929eb3571e1189907a2a18b721fa70946f3fd1814e1e971bc9001d060fd) · [Signed order](receipts/trade-order.json)

```sh
python3 tests/verify_trades.py --tx 0x4e23f929eb3571e1189907a2a18b721fa70946f3fd1814e1e971bc9001d060fd \
  --witness receipts/trade-order.json
```

**Next on Arbitrum.** Mirror the same TradeTape to **Robinhood Chain testnet** (chain 46630, an Arbitrum Nitro chain) once its faucet funds the deployer, then deploy to **Arbitrum One** after an external contract review and a production signer and gas budget. Each step and its cost is in [docs/ARBITRUM.md](docs/ARBITRUM.md#path-to-robinhood-chain-and-arbitrum-one). Paper credits have no cash value and the broker exercise binds no coverage.

## Try it in 60 seconds

Install Docker with Compose v2. From a shell, run

```sh
git clone https://github.com/ScalperhuBhai/lineholt.git && cd lineholt && docker compose up
```

Open **[localhost:8080](http://localhost:8080)** for the same landing page as the hosted site, then **[the terminal](http://localhost:8080/terminal/)** and **[the explorer](http://localhost:8080/explorer/)**. The first build downloads its dependencies. The default stack then runs offline with practice credits, an order book and archived evidence, and its explorer reads the public Arbitrum Sepolia tape when the network is available.

For a blockchain on your own laptop, run `docker compose --profile chain up`. Anvil (chain **31337**) supplies a funded development wallet, the worker deploys a local TradeTape, and the explorer switches to your local chain so you can verify your own fills. The first chain build also needs internet. No faucet or wallet installation is required for either tour.

1. **Trade an insured event.** In a fresh Los Angeles book, buy one Yes share at 42¢. Check Activity for the execution. In chain mode, sign with the development wallet and follow your fill into the trade tape.
2. **See it on chain.** Open **Explorer** in the terminal navigation and choose **Verify fill** on your trade.
3. **Fill a placement.** Open Broker placement. Two desks offered $700,000 of a $1 million request. Bid the remaining $300,000 at 3.50%. See who supplied each line and how the annual premium is calculated.
4. **Check a settlement.** Open Evidence. Replay the archived Mesa wildfire observation and compare the result with the public settlement receipt. For a different peril, use Create event to specify a question, source and settlement rule.

[![A signed paper order goes from the ticket to a verified local chain receipt](docs/trade-tour.gif)](docs/trade-tour.mp4)

**35-second walkthrough** of the v0.2.0 local Docker session, played at 1.39×. Follow one paper trade from wallet approval to a verified block. [Watch the full-resolution recording](docs/trade-tour.mp4) · [Explorer on a 360 px phone](docs/images/explorer-phone.png)

## Paper markets and evidence

A broker requests coverage, desks compete on rate and capacity, and the allocation determines the premium. Event markets let traders buy and sell outcomes under a published rule. The Mesa example includes an archived government fire perimeter. The Los Angeles exercise uses a fictional observation. A custom market uses the source and rule supplied by its creator. [Coverage exchange](docs/COVERAGE-EXCHANGE.md) · [Mesa source and archive](web/geography/receipt.json) · [Product scope](docs/PRD.md)

## Live on Arbitrum Sepolia

### Settlement receipts

The separate settlement registry contains two recorded paper settlements on **Arbitrum Sepolia (testnet), chain ID 421614**. The contract stores the outcome, zone and perimeter digests, evidence digest, and settlement time under a unique market ID. Sourcify found an exact match for both the creation and runtime bytecode. [Contract on Arbiscan](https://sepolia.arbiscan.io/address/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) · [Deployment transaction](https://sepolia.arbiscan.io/tx/0x3834d39f2b9a4ac626fcddac3471736d01eaec9eab258e78fa4fb58ecf47e926) · [Verified Solidity source](https://repo.sourcify.dev/421614/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F)

**Contract** `0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F`

| Paper settlement | Evidence committed | Transaction |
| --- | --- | --- |
| Mesa historical replay · **Void** | One archived WFIGS perimeter overlapped 0.9014 ha. The rest of the observation window is incomplete. [Evidence](receipts/mesa-void/evidence.json) | [View Mesa receipt](https://sepolia.arbiscan.io/tx/0xb63fd8e271f0025f362377b407a3a6fb5fc22d4a02966c515cebb95898fbbafa) |
| Los Angeles fictional rehearsal · **Yes** | The selected scenario specified 120 acres against a 100-acre threshold. Two availability records document the missing geometry. [Evidence](receipts/los-angeles-yes/evidence.json) | [View Los Angeles receipt](https://sepolia.arbiscan.io/tx/0x496d295dc74fcc7e3ba25bea85e314860f3b9c94f821e4515de9418a553b732c) |

Run this from the checkout to hash the evidence, reconcile both paper payouts and compare every stored field against the published receipts. It requires Python 3 and a network connection. No wallet or key is needed. For the offline evidence check, run `python3 tests/verify_receipts.py` alone.

```sh
python3 tests/verify_receipts.py --rpc-url https://sepolia-rollup.arbitrum.io/rpc --contract 0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F
```

The Docker terminal settles each new practice session locally. Publishing the two captured sessions was a separate recorder action. The receipt gives independent reviewers a fixed record to compare with the evidence. A complete observation history and independent review are still needed for broader use. [Path to Robinhood Chain and Arbitrum One](docs/ARBITRUM.md#path-to-robinhood-chain-and-arbitrum-one) · [Receipt format and bytes](receipts/README.md) · [Machine-readable deployment](receipts/arbitrum-sepolia.json)

## Architecture

```mermaid
flowchart LR
  Browser["Browser · bundled desk and map"] --> Engine["Rust paper engine"]
  Engine --> DB[("SQLite · balances, books, bids, fills")]
  DB --> Publisher["Bounded batch publisher"]
  Publisher --> Tape["Arbitrum Sepolia · TradeTape"]
  Tape --> Explorer["Explorer · reads public RPCs"]
  Explorer --> Proof["Verify fields, wallet and Merkle root"]
  Proof --> Browser
  Desk["Automated practice desk · every 2 h"] --> Engine
  Bundle["Archived WFIGS polygon + fixed zone"] --> Verify["Local hash and overlap checks"]
  Verify --> Browser
  Engine --> Capture["Two captured paper settlements"]
  Verify --> Capture
  Capture -. recorder publishes .-> Receipt["Arbitrum Sepolia · receipt registry"]
```

[Architecture and API](docs/ARCHITECTURE.md) · [Practice engine](docs/PRACTICE-ENGINE.md)

## Tested

v0.3.0 passed **31 Rust tests** with formatting and Clippy clean, **14 Solidity tests** (including 512 fuzz cases) and **11 worker tests** on a fresh clone. Both Docker tours passed in Chromium at 1440, 390 and 360 px with zero console errors: the offline stack read the public Sepolia tape in its explorer, and the chain profile signed a fill on Anvil and verified it in the terminal and the explorer. An emulated Linux ARM64 image passed the HTTP and browser tours. [Release verification](docs/VERIFICATION.md)

The original pilot passed **11 Rust tests**, including a deterministic **1,800-operation conservation test**. The measured public build passed 20 Rust tests, including the independent Los Angeles book, persistence and capacity-profile checks. Run `cargo test --locked` for the current tests. With Docker running, `python3 tests/smoke.py --restart` exercises the public HTTP API, independently recalculates the archived overlap, and checks state across a restart.

The December 7 public clone passed the trade, broker, settlement and evidence tour on native Linux AMD64. The same tour passed with networking disabled after the build and on an emulated Linux ARM64 image. Nine Solidity tests passed, including 512 fuzz cases. [Verification record](docs/VERIFICATION.md)

**100,000 simulated trading sessions completed 611,000 application requests with zero failures.** Peak concurrency reached 400 active sessions and 32 in-flight HTTP requests. The paper engine recorded 25,000 peer executions, 50,000 seed-desk executions and 10,000 broker bids. Request latency was 44.6 ms at p95. Opening and closing paper credits reconciled to the cent. [Measured ramp, machines and reproduction steps](docs/LOAD-TEST-100K.md) · [Raw summary JSON](docs/load-test-100k-summary.json)

**Peak concurrency test.** 10,000 simulated traders stayed active for a common 60 seconds at one scheduled operation per visitor every five seconds. The hold had 0.000% slot errors and 20.3 ms request p95 (21.5 ms from scheduled time). Up to 124 HTTP requests overlapped. [Measured ramp and reproduction steps](docs/LOAD-TEST-100K.md#peak-concurrent-simulated-sessions) · [Raw peak summary](docs/peak-concurrency-summary.json)

The original **synthetic 100-session load exercise** completed **902/902 requests** with **637 ms p95** latency. That measures an automated pilot workload. It provides no count of human users.

For 100k–1M registered accounts, a **design estimate** of 5% visiting in a peak hour and 12 asset reads each gives about 17–167 reads/s. If 10% of those visitors make two orders, average demand is 0.28–2.8 orders/s. The upper-end tenfold burst target is 28 orders/s. The measured workload used 1,000 separate books. Capacity for a million registered accounts or a single heavily traded book remains unmeasured. [Assumptions and test plan](docs/ARCHITECTURE.md#capacity-model)

These load measurements cover the December 7 engine. Capacity of the publication worker at that workload has not been measured.

## Roadmap and team

| Step | Deliverable | Status |
| --- | --- | --- |
| 1 | Product requirements, event rules and source receipt | Done |
| 2 | Rust matching, paper accounting and placement arithmetic | Done |
| 3 | Desktop and mobile terminal with a seeded book and archived map | Done |
| 4 | Working public paper pilot | Done |
| 5 | Broker validation on 20 cases with two independent desks | Planned |
| 6 | Independent evidence replay and Arbitrum settlement receipts | Two settlement receipts and the TradeTape are live on Sepolia, with a public explorer. Independent evidence review is pending. |
| 7 | Robinhood Chain testnet mirror, then Arbitrum One | Plan and costs in [docs/ARBITRUM.md](docs/ARBITRUM.md). Robinhood Chain testnet awaits faucet funding. Arbitrum One follows an external contract review. |
| 8 | Licensed counterparties, committed capital and funded products | Planned |

**Team:** Shreshtha Kumar, Yash Kumar. **Contact:** labs@vixitai.com. [Roadmap and acceptance criteria](docs/ROADMAP.md)

## Disclaimer

This is a paper demo. Practice credits have no cash value. The placement is fictional, no insurance is bound, and nothing here is an offer to trade for real money or obtain insurance.
