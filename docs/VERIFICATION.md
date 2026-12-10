# Reviewer verification record

## December 10 · v0.3.0 explorer and full site

A fresh clone of commit `509263296e0bf2a0f72fdab415c48027a6947077` ran on a disposable 16-vCPU Linux AMD64 machine. The later release commit adds only documentation, screenshots and chain numbers.

| Check | Observed result |
| --- | --- |
| Rust | `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked` passed. **31 tests.** |
| Solidity | `forge test`: **14 tests**, including two 256-run fuzz suites. |
| Publication worker | `python3 -m unittest test_anchor`: **11 tests**, including RPC failover, a pruned deployment block and malformed RPC replies. |
| Default Docker stack | Built and became healthy. `tests/smoke.py --restart` served the landing page, terminal and explorer, checked the `/explorer` redirect and passed the trading, settlement, placement and persistence checks. The browser tour passed at 1440, 390 and 360 px with six navigation links and zero console errors. Its explorer read the public Arbitrum Sepolia tape at 1440 and 360 px. |
| Chain profile | Anvil (31337), the local TradeTape and the worker started. A one-share order signed by the development wallet was confirmed on chain and verified in the terminal at three widths. The explorer switched to the local chain and verified the same fill at 1440 and 360 px. After a stop and start, the worker returned to `ready`, earlier fills kept their transactions, and new fills were confirmed. |
| Linux ARM64 | Buildx produced an ARM64 image. Under QEMU it passed the HTTP smoke test, a restart and the browser tour. Native Apple Silicon was not tested. |
| Repository scan | No private keys, tokens, host names, server paths or image metadata in the tracked tree. Docker uses Anvil’s public development accounts only. |

**Hosted site.** The landing page, terminal and API on vixitai.com/lineholt run the same engine source and the same web files as this commit, with one exception: the four `web/explorer/` files here add the Docker local-chain mode. Against Arbitrum Sepolia they behave identically. A browser check of the live API with these files showed the same totals, labels and passing proofs, with zero console errors. That explorer update is packaged and its release and rollback were rehearsed. It is not yet deployed.

On-chain state at release, read through two public RPCs that returned identical receipts: 6 fills in 4 batches across 3 markets, 1 wallet-signed fill, 2 settlement receipts and 0.00000744 test ETH spent on batches. The fills are 3 automated practice desk fills, 2 Lineholt audit orders and 1 wallet-signed release test. No outside visitor fills yet. The recorder held 0.000888 test ETH, at least 30 days at its daily cap. [Explorer](https://vixitai.com/lineholt/explorer/) · [Latest batch](https://sepolia.arbiscan.io/tx/0xabbff472e1bcc0a6e89b1a6df8ca6e1364a277999f916f7e54404c92e9adddfe)

## December 8 · Trade tape release

A fresh anonymous clone of commit `9a75b20584015d2189e18f8f3eee100a621a014b` ran on a disposable AWS machine. The default Compose stack passed the trade, broker, settlement, evidence and restart checks. The chain profile produced a wallet-signed fill and a verified local receipt. Stopping and starting both services preserved the block, fill and signature. A separate emulated ARM64 build passed the HTTP tour and restart check. Node verified independent hash vectors and rejected corrupted proofs.

The release candidate `86d253e4087443f9a74c513d6cff8e86555720c2` was also cloned anonymously. Chromium tested both modes at 1440, 390 and 360 pixels. Each tour passed with zero browser exceptions or console errors. The local recording shows 48.8 seconds of browser activity in 35 seconds (1.39×). Rust formatting and Clippy passed, with 29 Rust tests, 14 Foundry unit/fuzz tests and eight publisher regressions. [Docker recording](../docs/trade-tour.mp4) · [Repeat the tour](REVIEWER-TOUR.md)

The live browser tour used Chromium and an ephemeral zero-balance wallet supplied to the browser through EIP-1193. It signed the typed order, matched one Yes share at 42¢, observed pending then confirmed, and checked the receipt from all three viewport sizes. The Python verifier independently compared the transaction input, all emitted fill fields, the batch root and signer using two public Sepolia RPC providers. Execution and publication depend on the matching engine and recorder. The signature proves authorization of the quoted order. [Live transaction](https://sepolia.arbiscan.io/tx/0x4e23f929eb3571e1189907a2a18b721fa70946f3fd1814e1e971bc9001d060fd) · [Wallet witness](../receipts/trade-order.json) · [Verified contract source](https://repo.sourcify.dev/421614/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370)

| Measurement | Result |
| --- | ---: |
| Sepolia deployment gas | 595,907 |
| First signed live fill, gas used | 80,581 |
| First signed live fill, test ETH paid by the recorder | 0.000001611942324 |
| Local Anvil, ten signed fills with off-chain recovery | 385,539 gas per batch |
| Local Anvil, ten signed fills with additional on-chain recovery | 439,885 gas per batch |

The local comparison averages 38,553.9 and 43,988.5 gas per fill. Actual Sepolia fees depend on batch size and network conditions. At the measured one-fill fee, eight batches per day for seven days would cost about **0.00009027 test ETH**. The configured fee budget caps new daily exposure at 0.000045 test ETH, or 0.000315 over seven days. A capped publisher keeps the pending queue. [Reproduce the local gas comparison](../contracts/tape/README.md) · [Arbitrum network and faucet information](https://docs.arbitrum.io/chain-info)

## December 7 · Initial reviewer release

On December 7, 2026, a fresh, anonymous clone of the public Docker release at `b71dd087e86cb3498a570afda0972aad6aa401a7` ran on a temporary Linux AMD64 machine. The tests used isolated demo sessions. [Tested release](https://github.com/ScalperhuBhai/lineholt/commit/b71dd087e86cb3498a570afda0972aad6aa401a7)

| Check | Observed result |
| --- | --- |
| One-command startup | Docker Compose built the image and reached healthy status. The application ran as user and group 10001. |
| Trading and session isolation | A buy of 100 Yes at 42¢ filled 80 and left 20 open. The tour checked retry, cancel, sell and balances. Another browser session had its own Los Angeles book. |
| Broker placement | A $300,000 indication at 3.50% filled the fictional $1 million request and brought the annual paper premium to $32,500. |
| Settlement and evidence | The tour settled both example markets, checked the bundled hashes and calculated a 9,014.30-square-metre overlap in the partial Mesa archive. |
| Persistence and offline operation | The smoke test checked state after a container restart. The review also ran the full API tour inside a container with networking disabled after the build. |
| Linux ARM64 | Buildx produced an ARM64 image. The API tour and a restart health check passed under QEMU on the AMD64 machine. Native Apple Silicon was not tested. |
| Desktop and phone | Browser tests captured trading, broker placement and evidence at desktop and phone viewport sizes. [Screenshots](../README.md#inside-the-local-demo) |

The following contract and evidence checks ran after the Docker release. Nine Solidity tests passed, including two 256-case fuzz suites. Sourcify matched the registry’s creation and runtime bytecode. The paper evidence verifier recomputed both published settlements and read back every field through a second public Arbitrum Sepolia RPC. The updated terminal receipt dialog also passed desktop and phone browser checks. Opening it made zero external requests. [Verify the two receipts](../README.md#live-on-arbitrum-sepolia)

To repeat the API tour, start the local stack and run `python3 tests/smoke.py --restart`. To check the captured settlements offline, use `python3 tests/verify_receipts.py`. For the Solidity suite, run `forge test` in `contracts/`.
