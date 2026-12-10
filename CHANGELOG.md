# Changelog

## v0.3.0 · December 11, 2026

- **Lineholt on Arbitrum explorer** at `/explorer/` (live at [vixitai.com/lineholt/explorer](https://vixitai.com/lineholt/explorer/)). It reads TradeTape and the settlement registry straight from public Arbitrum Sepolia RPCs with failover. It shows the latest block, gas price, recorder balance and runway, worker status, on-chain totals, every batch and fill with Arbiscan links, and both settlement receipts. **Verify** recomputes each Merkle root in the browser. With the Docker chain profile it reads the local Anvil chain instead.
- **The repository now contains the whole public site.** The landing page that runs at vixitai.com/lineholt is served at `/`, the terminal at `/terminal/` and the explorer at `/explorer/`, in Docker exactly as on the hosted site.
- **Steady, labelled activity on chain.** `LINEHOLT_PRACTICE_CADENCE` and `LINEHOLT_PRACTICE_BURST` let the engine run the automated practice desk on a fixed schedule. The hosted pilot runs two ticks every two hours. Its fills are labelled **Automated desk** in the terminal and explorer, and visitor requests no longer advance the desk.
- **A more resilient publication worker.** `TAPE_RPC_URLS` adds RPC failover. The worker no longer exits when a pruned public RPC cannot serve the deployment block, and RPC errors at startup retry with backoff. Only an identity mismatch stops it.
- **Terminal fixes.** An Explorer link in the navigation, a paper portfolio view, fill provenance labels (automated, audit, release test), phone tables that keep the chain status and premium columns at 360 px, and a catalog that hides old QA markets.
- The reviewer tour checks six navigation links, the landing page and an explorer proof at 1440 and 360 px. The smoke test checks the three pages and the `/explorer` redirect.
- New [docs/ARBITRUM.md](docs/ARBITRUM.md) with the deployment, gas budget and the path to Robinhood Chain testnet and Arbitrum One. Third-party web files are listed in [THIRD_PARTY.md](THIRD_PARTY.md).

## v0.2.0 · December 8, 2026

- Each new matched paper order writes its fills to a durable journal in the matching transaction. Market sequences advance one fill at a time.
- Wallets can sign typed orders with a limit, quantity, nonce, expiry, market and chain. The trading account still uses practice credits.
- Added the TradeTape contract, a capped publication worker and a browser proof for each confirmed fill. The settlement registry remains available for evidence replay.
- Added a local chain profile with a funded development wallet, an independent Python verifier, a first-run guide and phone navigation sized for 360 px and 390 px.
- The repository includes the original simulated load measurements. They describe the December 7 build and workload.

## December 7, 2026

Published the one-command paper terminal, broker desk, settlement evidence, two Arbitrum Sepolia settlement receipts, and the simulated session and peak concurrency reports.
