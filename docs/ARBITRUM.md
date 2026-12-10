# Lineholt on Arbitrum

Lineholt matches paper insurance-risk trades in a Rust engine and publishes every matched fill to a public trade tape on Arbitrum. The engine keeps order matching fast and private to the exchange. The chain is the shared record anyone can check. This page explains what is deployed today, how to check it without trusting Lineholt, what it costs, and the concrete path to Robinhood Chain and Arbitrum One.

Everything below is testnet and paper. Practice credits have no cash value, the placement is fictional and no insurance is bound. Lineholt is not endorsed by Offchain Labs, the Arbitrum Foundation or Robinhood.

## What is live

| Piece | Where | Proof |
| --- | --- | --- |
| Chain explorer | [vixitai.com/lineholt/explorer](https://vixitai.com/lineholt/explorer/) | Reads Arbitrum Sepolia directly in the browser through three public RPCs with failover. Recomputes each batch’s Merkle root from the chain receipt. |
| TradeTape contract | Arbitrum Sepolia `0xD700880dC7B159a81C7B0f081dF7660b6E5c7370` | [Arbiscan](https://sepolia.arbiscan.io/address/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370) · [Sourcify exact match](https://repo.sourcify.dev/421614/0xD700880dC7B159a81C7B0f081dF7660b6E5c7370) |
| Settlement registry | Arbitrum Sepolia `0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F` | [Arbiscan](https://sepolia.arbiscan.io/address/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) · [Sourcify exact match](https://repo.sourcify.dev/421614/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F) |
| Recorder | `0xa14f2f5Cf10AaB2AeC16CEA201f35FF83bcb6e0B` | The only address either contract accepts writes from. [Balance and history](https://sepolia.arbiscan.io/address/0xa14f2f5Cf10AaB2AeC16CEA201f35FF83bcb6e0B) |
| Publication worker | [contracts/tape/anchor.py](../contracts/tape/anchor.py) | Batches committed fills, reserves the fee before sending, checks receipts and logs before marking a fill confirmed. |
| Automated practice desk | [src/practice.rs](../src/practice.rs) | Two automated paper ticks every two hours (10 minutes past even UTC hours). Their fills carry the source `practice_automated` and show as **Automated desk** in the terminal and explorer. |

The current counts, taken from chain at release time, are in the [README](../README.md#trades-on-arbitrum). The explorer always shows the live numbers.

## Where each fill comes from

The tape stores pseudonymous participant tags, never names or accounts. The engine adds the source when the explorer asks it about a fill:

- **Automated desk**: the scheduled practice desk trading against simulated desks. It keeps the tape active and is never counted as a user.
- **Visitor order**: a browser session on the hosted terminal.
- **Wallet-signed**: the order terms were signed with EIP-712 by the trader’s own wallet. The fill commits to the signer and the order digest.
- **Audit order** and **Release test**: orders placed by Lineholt’s own release checks. Their fill IDs are listed in [web/assets/fill-origin.js](../web/assets/fill-origin.js).

## Check it yourself

1. Open the [explorer](https://vixitai.com/lineholt/explorer/) and choose **Verify batch** or **Verify fill**. The browser reads the transaction receipt from a public RPC, rebuilds the Merkle tree from the emitted `Fill` events and compares the root with the `Batch` event. When the engine is reachable it also checks the engine’s own Merkle path for that fill.
2. Recover a wallet-signed fill’s signer from the published order: `python3 tests/verify_trades.py --tx 0x4e23f929eb3571e1189907a2a18b721fa70946f3fd1814e1e971bc9001d060fd --witness receipts/trade-order.json`.
3. Reconcile both settlement receipts against their evidence bytes: `python3 tests/verify_receipts.py --rpc-url https://sepolia-rollup.arbitrum.io/rpc --contract 0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F`.
4. Run the whole thing on your laptop: `docker compose --profile chain up`, trade at [localhost:8080/terminal/](http://localhost:8080/terminal/), then open [localhost:8080/explorer/](http://localhost:8080/explorer/). The explorer switches to your local Anvil chain (31337) and verifies your own fill.

## Cost and gas budget

One batch costs about 81,000 gas for one fill and about 33,000 gas for each additional fill. At the Arbitrum Sepolia gas price of 0.02 gwei, a two-fill batch costs about 0.0000023 test ETH. The worker enforces hard limits so a funded recorder cannot be drained by traffic:

| Limit | Arbitrum Sepolia profile |
| --- | --- |
| Transactions per UTC day | 24 in total, 12 for wholly automated batches |
| Fee exposure per UTC day | 0.000029 test ETH in total, 0.000028 for automated batches |
| Reserve kept in the recorder | 0.000015 test ETH |
| Runway | At least 30 days at the daily cap, whatever the traffic |

Visitor and wallet-signed fills are published before automated ones. When the cap or the balance is reached, fills stay queued and the terminal says why. The explorer shows the recorder balance and the remaining runway.

## Path to Robinhood Chain and Arbitrum One

**Robinhood Chain testnet (next).** Robinhood Chain Sepolia (chain 46630) is an Arbitrum Nitro chain whose parent is Ethereum Sepolia. It has public RPCs and a Blockscout explorer. The plan:

1. Fund the Lineholt deployer on chain 46630 from the Robinhood Chain faucet. The faucet requires a human browser check, which an automated release cannot pass.
2. Deploy the same `LineholtTradeTape` bytecode with the same recorder and verify the source on Blockscout.
3. Add a mirror mode to the worker. It re-sends each confirmed Sepolia batch’s identical `recordBatch` calldata to chain 46630, with its own nonce, journal, fee caps and receipt checks. The contract’s per-market sequence makes a skipped or reordered batch revert.
4. Show the mirrored batch next to the Sepolia batch in the explorer.

The deployment costs about 600,000 gas, or roughly 0.000006 ETH at the current 0.01 gwei.

**Arbitrum One (after review).** A mainnet deployment needs an external review of both contracts, a funded production recorder kept in a hardware or managed signer instead of a host keystore, a production gas budget and the explicit approval of the Lineholt founders. The tape stays a record of paper trades until licensed counterparties and committed capital exist. See the [roadmap](ROADMAP.md).

**Why Arbitrum.** Batches are cheap enough to publish every match, the EVM lets reviewers verify everything with standard tools, and Orbit chains such as Robinhood Chain offer a dedicated settlement layer for a regulated product later without changing the contract.
