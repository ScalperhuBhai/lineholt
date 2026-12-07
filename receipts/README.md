# Two paper settlement receipts

These packages record two balances actually settled by the public Docker paper engine on December 7, 2026. Each started in its own fresh cookie session. Both bought ten Yes shares at 42 cents and then settled. The capture script performed a second `GET` and checked that its decoded response matched the settlement response. The published files contain the response body and public command IDs; the session cookies stayed in memory on the capture machine.

| Package | Evidence and result | Paper credits after the buy | Paper credits after settlement |
| --- | --- | ---: | ---: |
| [Mesa](mesa-void/evidence.json) | **Void.** The single archived polygon overlaps 0.9014 ha of a one-hectare study threshold. Coverage of the full day is incomplete. Each share redeemed for 50 cents. | 9,995.80 | 10,000.80 |
| [Los Angeles](los-angeles-yes/evidence.json) | **Yes.** The fictional rule defines a 100-acre threshold and its selected scenario specifies 120 acres. Each Yes share redeemed for 100 cents. | 9,995.80 | 10,005.80 |

Both settlement activity entries carry Unix time `1796670516`, or `2026-12-07T19:08:36Z`. The observer finished the Mesa confirmation at `19:08:36.894Z` and the Los Angeles confirmation at `19:08:36.915Z`. The engine source revision was `b71dd087e86cb3498a570afda0972aad6aa401a7`. The response reports when the paper ledger settled. A blockchain block containing a recorder transaction has its own publication time.

[View the registry and both transactions](../README.md#live-on-arbitrum-sepolia) · [Deployment addresses and transaction hashes](arbitrum-sepolia.json)

## Exact commitments

- **`marketId`** is SHA-256 over the UTF-8 bytes of the literal `marketLabel` in each `evidence.json`, without a trailing newline. The case, settlement second and public replay command ID identify that particular session's settlement. Another session or replay gets another identity.
- **Mesa `zoneSha256` and `perimeterSha256`** are SHA-256 over the complete bundled [zone GeoJSON](../web/geography/zone.geojson) and [archived NIFC perimeter GeoJSON](../web/geography/perimeter.geojson). The [archive source receipt](../web/geography/receipt.json) and [evidence manifest](../web/geography/evidence.json) are included by hash.
- **Los Angeles `zoneSha256` and `perimeterSha256`** are SHA-256 over [the zone availability marker](los-angeles-yes/zone-availability.json) and [the perimeter availability marker](los-angeles-yes/perimeter-availability.json). Each marker records `not-supplied` for its role. This exercise specifies scalar acreage and supplies no geometry or observed fire boundary. The [archived rule response](los-angeles-yes/rules.json) gives the fictional observation. Neither hash refers to Mesa.
- **`evidenceSha256`** is SHA-256 over the full bytes of that package's `evidence.json`, including its trailing line feed. Its `filesSha256` map binds the raw Docker action response and all referenced inputs. The observer's summary records the requests, the timestamp from the engine, and the confirmation time.
- **`outcome`** encodes Yes as `0`, No as `1`, and Void as `2`. **`settledAt`** uses the engine activity entry's Unix timestamp. The six ABI arguments are stored in the [Mesa parameters](mesa-void/parameters.json) and [Los Angeles parameters](los-angeles-yes/parameters.json).

The offline check validates file integrity, computes the Mesa overlap from the original coordinates, and reconciles the released shares and credits. A contract check establishes that the recorder published the same tuple. The paper engine's HTTP response is an archived observation; it carries no separate cryptographic signature from a wildfire authority or the engine.

## Check the records

Run from the repository root. The local verification uses only the Python standard library.

```sh
python3 tests/verify_receipts.py
```

To compare the same bytes to an existing deployment, set `ARB_SEPOLIA_RPC_URL` to an Arbitrum Sepolia RPC and `LINEHOLT_RECEIPTS_ADDRESS` to the published contract address. The verifier checks chain ID `421614`, the existence of each market ID, and all five returned fields using read-only RPC calls. It uses no wallet or signing key.

```sh
python3 tests/verify_receipts.py \
  --rpc-url "$ARB_SEPOLIA_RPC_URL" \
  --contract "$LINEHOLT_RECEIPTS_ADDRESS"
```

## Rehearse the capture

With the Docker demo running locally from your checkout, create a **new** output directory. The capture script submits orders and settlements only to the supplied paper API. Supply `--revision COMMIT` if the running image was built from a different revision than your current `HEAD`.

```sh
python3 receipts/capture.py fresh-paper-receipts
python3 tests/verify_receipts.py --receipts fresh-paper-receipts
```

This produces separate replay IDs and current engine timestamps. The two original packages remain independently reproducible as hash commitments to their preserved bytes.
