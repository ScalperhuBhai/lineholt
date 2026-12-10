# Three-minute reviewer tour

## Sign a paper order and verify the fill

From the checkout, run `docker compose --profile chain up`. Open [localhost:8080/terminal/](http://localhost:8080/terminal/). Allow the local chain a few seconds to deploy the tape. The trade tape identifies the connected network.

1. Open the seeded Los Angeles market and buy one Yes share at 42¢. In the order review, choose the local funded development account and authorize the typed order.
2. In Positions or Activity, follow the fill to **Trade tape**. Look for **Pending**, then **Confirmed**. Open the fill and select **Verify this fill**. The browser reads the transaction and checks the emitted fields and the path to the batch root.
3. Copy the local contract and transaction from the fill. From the checkout, run

```sh
python3 tests/verify_trades.py --chain-id 31337 --rpc-url http://localhost:8545 \
  --contract "$TAPE_CONTRACT" --tx "$BATCH_TX"
```

4. Open **Explorer** in the terminal navigation, or [localhost:8080/explorer/](http://localhost:8080/explorer/). It reads your local Anvil chain (31337), lists each batch with its fills, labels automated practice fills and recomputes the Merkle root when you choose **Verify fill**. The hosted explorer does the same against Arbitrum Sepolia: [vixitai.com/lineholt/explorer](https://vixitai.com/lineholt/explorer/).

Anvil’s accounts are development accounts for this laptop. The publisher uses a separate local signer. Restarting both services preserves the chain and the database in named volumes. To run a completely offline copy after the chain tour, stop the chain project with `docker compose --profile chain down` and start a separate project with `docker compose -p lineholt-offline up`. The existing chain project retains its receipt history.

On the live terminal, connect a wallet on Arbitrum Sepolia to sign a paper order. The wallet needs no test ETH for that signature. The Lineholt service pays the fee to publish a batch. Gas and daily publication limits appear in the tape when they delay confirmation.


Start `docker compose up` in the repository. After the first build, open [localhost:8080](http://localhost:8080) for the landing page and [localhost:8080/terminal/](http://localhost:8080/terminal/) for the terminal. Its explorer reads the public Arbitrum Sepolia tape. Each browser profile has its own LA rehearsal. A new private browsing session is convenient for repeating the first trade.

## 1. Trade the Los Angeles rehearsal

Open [Trading](http://localhost:8080/terminal/#market). Select **Buy**, **Yes**, a limit of **42¢** and **100 shares**. Review and confirm. A fresh seed book sells 80 shares for 33.60 paper credits. At your 42¢ limit, 20 shares remain in the order list and reserve 8.40 credits. Cancel the remainder, then select **Sell**, **Yes**, **40¢**, **10 shares**, review and confirm. You have 70 Yes shares. A refresh retains them.

Select **Review settlement**. Inspect the rule and choose a paper observation. A Yes rehearsal pays 70 paper credits on those remaining shares. The featured Los Angeles observations are fictional. They do not use the historical Mesa perimeter.

## 2. Complete the fictional placement

Open [Broker placement](http://localhost:8080/terminal/#placement). Read the initial $200,000 and $500,000 desk indications. Enter **300000** for your line and **3.50** for its annual percentage rate. Review and confirm. The screen should show **$1,000,000 fully indicated** and **$32,500 annual premium**. Withdrawing your line reopens the $300,000 gap.

## 3. Verify the historical evidence and settle Void

If you want to see a credit payout, first open the [Mesa trading replay](http://localhost:8080/terminal/#mesa) and buy ten Yes shares at 42¢. Then open [Evidence](http://localhost:8080/terminal/#evidence). Inspect the frozen zone, archived WFIGS perimeter, capture timestamp and digests. Run the verification control. The included polygon covers 9,014.30 square metres within the zone, below the one-hectare trigger. Incomplete observations for the rest of the window make Void the evidence-supported outcome. Apply it to the historical replay. Ten shares return five paper credits. [Archived perimeter](../web/geography/perimeter.geojson) · [Source receipt](../web/geography/receipt.json)

Two captured sessions have public testnet receipts. Open a transaction, then run the read-only Python check in the README to compare its recorded fields with the exact archived bytes. Your own sessions stay local. [Check the published Mesa and Los Angeles receipts](../README.md#live-on-arbitrum-sepolia)

## 4. Publish a new event

Open [Create event](http://localhost:8080/terminal/#create). Choose a new question, a future close time, an evidence source and an unambiguous Yes rule. For an offline example, use the bundled evidence path supplied by the form or enter `/geography/evidence.json`. Confirm publication and open the event in the catalog. A second browser session can inspect the new shared market without access to your private LA book.

## Repeat the automated tour

Keep the local Docker server running. From the checkout run:

```sh
python3 tests/smoke.py --restart
```

The smoke test creates synthetic sessions, exercises the public API, verifies source hashes and checks that balances, settlement and ownership survive a container restart. To start over with an empty named volume, run `docker compose down -v`. The next `docker compose up` seeds fresh data.
