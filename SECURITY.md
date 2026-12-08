# Security

For a private report, contact **labs@vixitai.com**. Include the affected version, the observed behavior and a minimal description using a synthetic session. Keep session cookies, desk invitations and personal information out of public issues.

This repository is a local paper demonstration. Browser sessions control simulated balances only. Use a trusted machine for the demo. Docker publishes port 8080 on the host.

The chain profile exposes its unlocked development node only on laptop loopback. Use its funded accounts only in that local project. The live paper terminal requests an order signature on Arbitrum Sepolia. The publisher uses a different, gas-limited recorder. Public fills expose a salted participant tag, execution fields and, for signed orders, a wallet address, digest and signature. A signature can link the fill to that address. [Tape contract and budget](contracts/tape/README.md)
