# Paper trade tape

`LineholtTradeTape` records paper fills for one immutable recorder. Each market starts at sequence 1. A batch contains 1–50 consecutive fills. A signer and order digest identify the associated signed intent when present. The recorder contract trusts the paper engine’s signature verification. The public verifier can independently recover the wallet and compare the intent with execution. The settlement receipt registry has its own address and interface.

## Build and reproduce

From `contracts/`:

```sh
forge build --offline
forge test --offline -vv
python3 script/refresh-tape-artifact.py --check
python3 -B tape/test_anchor.py -v
```

Use the pinned Solidity 0.8.24 compiler and Foundry 1.5.1. The Python check uses the `cast` executable on PATH, or the file named by `TAPE_CAST`. The artifact bundles the creation code and runtime code, including the compiler’s immutable address offsets. The worker checks the deployed code bytes and recorder before binding the engine database.

On Anvil chain 31337, the transaction receipt for ten signed fills reported **385,539 gas** for `recordBatch`. The same ten fills and valid signatures used **439,885 gas** through `recordWithRecovery`, an increase of **54,346 gas (14.1%)**. The comparison used two fresh instances of the same comparator bytecode with identical initial storage. Each transaction recorded the same events and root. The second transaction included the ten signature tuples, recovered each signer from its intent digest and checked the result before recording. These numbers measure local EVM gas. Arbitrum execution and data fees depend on the actual transaction.

To reproduce and print the two transaction hashes, block hashes and actual receipt gas, set `ETH_RPC_URL` to the isolated Anvil and run `script/gas-tape-local.sh`. For a compiler-only comparison, `forge test --match-test testGasTenSignedFillsRecorderVsRecovery -vv` reports 393,342 and 449,671 gas using a call bracket plus calculated intrinsic calldata cost. The call bracket includes benchmark harness overhead.

## Local Docker

From the repository root:

```sh
docker compose --profile chain up --build -d --wait
docker compose logs tape
```

The local profile starts a private Anvil 31337 network, the Rust service and the `local` worker. The worker reads the funded Anvil dev deployer, creates a randomly generated encrypted local recorder in its shared data directory and funds it once via the Anvil RPC. It verifies deployment bytecode and binds the SQLite outbox. Keep the application and chain volumes together when restarting. Anvil’s unlocked developer accounts are intended for loopback use. The worker’s local initialization checks both chain ID and Anvil’s client name.

## Operator deployment

Use a separate deployment signer and a dedicated recorder with a small testnet balance. From `contracts/`, supply the operator’s RPC through `ETH_RPC_URL`. The first command simulates deployment.

```sh
script/deploy-tape.sh 421614 "$RECORDER_ADDRESS" --keystore "$DEPLOYER_KEYSTORE"
script/deploy-tape.sh 421614 "$RECORDER_ADDRESS" --keystore "$DEPLOYER_KEYSTORE" --broadcast
cast call "$TAPE_CONTRACT" 'recorder()(address)'
forge verify-contract --chain 421614 --verifier sourcify --watch \
  --constructor-args "$(cast abi-encode 'constructor(address)' "$RECORDER_ADDRESS")" \
  "$TAPE_CONTRACT" src/LineholtTradeTape.sol:LineholtTradeTape
```

If the deployment platform has a Solidity compiler in a nonstandard path, pass `--use` to the local Forge build. Publish the exact source tree and optimizer settings alongside the deployment receipt. The immutable recorder’s encryption password and keystore belong in separate private files. A shell environment for the worker needs these values.

| Variable | Use |
|---|---|
| `TAPE_DB` | Existing, initialized Rust engine SQLite database on a local writable filesystem |
| `TAPE_CHAIN_ID` | 421614 for Arbitrum Sepolia or 31337 for an isolated Anvil |
| `TAPE_RPC_URL` | RPC for that exact chain |
| `TAPE_RPC_URLS` | Optional comma-separated failover list for the same chain (overrides `TAPE_RPC_URL`). Calls move to the next endpoint on an error and return to the first five minutes later |
| `TAPE_CONTRACT`, `TAPE_RECORDER` | Deployed trade-tape address and its immutable recorder |
| `TAPE_KEYSTORE`, `TAPE_PASSWORD_FILE` | Readable encrypted Ethereum keystore and a private password file |
| `TAPE_DAILY_CAP_WEI` | Maximum daily fee exposure in integer wei |
| `TAPE_MAX_TX_PER_DAY` | Daily transaction ceiling, default 144 |
| `TAPE_MAX_BACKGROUND_TX_PER_DAY`, `TAPE_BACKGROUND_CAP_WEI` | Additional UTC ceilings for wholly automatic practice traffic, default one quarter of daily count (at least one) and fees. Set the count to 0 to reserve all slots for markets with visitor fills. |
| `TAPE_MIN_BALANCE_WEI` | Minimum balance to preserve after the maximum estimated transaction fee |
| `TAPE_CONFIRMATIONS` | Blocks including the inclusion block, default 3 |
| `TAPE_GENESIS_BLOCK` | Optional deployment block to check against the compiled runtime. Best effort: pruned public nodes cannot serve old state, so when no endpoint can, the worker logs it and relies on the latest runtime and recorder checks |
| `TAPE_STATE_DIR` | Private local signer/bootstrap directory, default `tape-worker/` beside the database |
| `TAPE_CAST`, `TAPE_POLL_SECONDS` | Optional Foundry executable path and poll interval, default 3 seconds |

Launch `python3 -B contracts/tape/anchor.py run` with those environment values, or run the sidecar image with command `run`. Mount the SQLite directory read/write so WAL and lock files are shared with Rust. Mount each signer file read-only. Use the same dedicated service UID as the database owner. A process supervisor can restart after an RPC outage. The sidecar prints RPC method names and numeric error codes. It keeps signed bytes inside the private SQLite journal.

## Batch and recovery behavior

The worker reads only fills recorded under its exact chain and contract. Each domain’s sequence comes from SQLite. An offline domain is permanently separate. At 50 waiting fills or an oldest fill age of 30 seconds, it checks the next on-chain sequence, computes ABI calldata and Merkle root, estimates fees and reserves the full signed gas ceiling. Each signed batch uses zero ETH value. A single writer lock and a durable journal entry precede broadcast. A restart or dropped transaction reuses the same signed bytes. The recorder should have no unrelated pending transactions.

The queue prioritizes a market with a signed fill, then any market with a visitor fill, then wholly automated practice markets. Within a priority group it serves the least recently anchored market first. A queued visitor behind earlier automatic fills advances its market’s contiguous prefix. When a complete batch exceeds the fee or remaining-balance allowance, the worker estimates shorter prefixes and can choose a different eligible market. The Arbitrum Sepolia profile allows 24 total and 12 background transactions per UTC day. It caps total daily expenditure at 29,000,000,000,000 wei (28,000,000,000,000 for background) and preserves 15,000,000,000,000 wei in the recorder, so the funded balance lasts at least 30 days at any traffic. An unreachable RPC during startup keeps the status `offline` and retries with backoff. Only an identity mismatch stops the worker.

A Merkle leaf is Keccak-256 of ABI-encoded `(bytes32 marketId,uint64 seq,bytes32 fillId,uint8 outcome,uint8 side,uint8 price,uint64 shares,bytes32 makerTag,bytes32 takerTag,address signer,bytes32 orderDigest)`. Nodes follow stored sequence order. At each level, duplicate an odd final node, sort each adjacent pair by its 32-byte value and hash their concatenation.

On confirmation the worker checks every log address, indexed topic and data word, then atomically publishes its inclusive sequence range, transaction hash, block, root and domain. When a mined block leaves the canonical chain, it withdraws the affected public index and reconciles from the stored transaction. An unexpected consumed nonce, an outbox gap, an invalid receipt or a reverted batch pauses publishing for investigation. In a restored database, retain its outbox, journal, bindings and batch index together with the matching chain history.

The UTC daily count includes transactions staged today, mined today or still pending from an earlier day. For mined transactions the fee uses receipt gas used times effective gas price. Pending transactions reserve their full signed ceiling, including when retried. A low balance or a reached cap leaves the outbox intact. The worker updates its engine heartbeat at least every 15 seconds under normal polling and records offline status on a graceful stop. The engine reports an aged heartbeat if a worker dies. `--once` performs a single pass. `--flush` lets a rehearsal publish a partial batch without the age delay. Local and production workers use the same sequence, receipt, domain and accounting checks.
