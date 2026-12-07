# Reviewer verification record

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
