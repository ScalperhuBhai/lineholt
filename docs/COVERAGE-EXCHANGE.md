# Paper coverage placement

In the fictional $1 million California dwelling exercise, Summit indicates $200,000 at 3.00% ($6,000 annually) and Pacific indicates $500,000 at 3.20% ($16,000). The broker sees $700,000 indicated and $300,000 still open. A $300,000 line at 3.50% adds $10,500. All three lines together indicate $1 million at $32,500 before taxes and fees. Withdrawing the last line restores the gap.

The seed exercise runs in the reviewer’s own session. Open **Broker placement**, review the amount and rate, then confirm. `POST /api/action` accepts the `bid` action; `rateBps: 350` means 3.50%. Results include the current indicated capacity, open amount and illustrative premium.

The engine also supports private requests and competing bids. A requester freezes common terms, creates an invitation and shares it with participating paper desks. The requester sees the set of bids. Each desk can review or withdraw its own line before close. Allocation sorts by rate, then by submission order for a tie. An oversized line can receive a partial allocation. Closing a fully indicated request produces a paper quote with a 24-hour acceptance window. Inspect the [implementation](../src/placement_exchange.rs) for request versioning, role checks and retry behavior.

The exercise neither verifies actual carrier capacity nor binds coverage. Real placement requires licensed counterparties and signed operating arrangements. [Roadmap](ROADMAP.md)
