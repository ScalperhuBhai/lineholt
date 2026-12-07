# Settlement receipts

`LineholtReceipts` records a paper market’s outcome and three SHA-256 digests. The deployer chooses the recorder at construction. The address is immutable. Each market ID can be recorded once, and anyone can read the result.

## Receipt fields

| Field | Encoding |
| --- | --- |
| Market ID | A unique 32-byte key for the settlement instance. The published evidence manifest should specify how to reproduce it. |
| Outcome | `0` for Yes, `1` for No, `2` for Void. |
| Zone, perimeter and evidence | SHA-256 of the exact published bytes for each artifact, including whitespace and final newlines. Pass each 32-byte digest directly. |
| Settlement time | Unix seconds from the paper engine, greater than zero and at or before the recording block’s timestamp. |

The recorder attests to those fields. A reviewer checks the underlying evidence separately, including the distinction between an observed footprint and a fictional exercise fixture.

## Compile and test

From this directory, run `forge fmt --check` and `forge test`. The project uses Solidity 0.8.24, the Paris EVM target and 200 optimizer runs. Tests include two 256-case fuzz suites and use Foundry’s built-in cheatcodes. The generated ABI and creation bytecode appear in `out/LineholtReceipts.sol/LineholtReceipts.json`.

## Operator commands

Set `ETH_RPC_URL` to an Arbitrum Sepolia RPC. Supply the recorder’s **public** address separately from the external Foundry signer. To simulate deployment using a named, encrypted Foundry account, run the following from this directory.

```sh
script/deploy.sh "$RECORDER_ADDRESS" --account "$DEPLOYER_ACCOUNT"
```

Append `--broadcast` to publish. Use `--keystore "$DEPLOYER_KEYSTORE"` in place of `--account` to select an encrypted keystore file. Foundry handles the password prompt. Both the launcher and the deployment script check chain ID 421614.

After deployment, a reviewer can query the recorded fields using only a public contract address, market ID and RPC.

```sh
cast call "$RECEIPT_CONTRACT" 'recorder()(address)'
cast call "$RECEIPT_CONTRACT" 'hasReceipt(bytes32)(bool)' "$MARKET_ID"
cast call "$RECEIPT_CONTRACT" 'getReceipt(bytes32)(uint8,bytes32,bytes32,bytes32,uint64)' "$MARKET_ID"
```

The indexed market ID in `ReceiptRecorded` lets reviewers locate the originating transaction in a block explorer. `getReceipt` returns the fields stored in the contract.
