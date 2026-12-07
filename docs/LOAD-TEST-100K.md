# 100,000 simulated trading sessions

**100,000 distinct simulated traders completed 611,000 of 611,000 application requests on December 7, 2026.** Peak concurrency was **400 active trading sessions** and **32 in-flight HTTP requests**. The ledger reconciled to the cent. [Raw summary JSON](load-test-100k-summary.json)

The run recorded **75,000 executions**. In 25,000 executions, two separate simulated traders matched with one another. A further 50,000 executions matched a trader with the funded seed desk. Each peer execution created one complementary Yes/No pair. Each seed execution sold one existing Yes share. The database also confirmed 100,000 cancellations and 10,000 successful paper broker bids.

## Measured ramp

Counts and latency in each row cover only the newly admitted sessions. All four rows finished with zero failed requests and zero cents of discrepancy. The original admission diagnostic and the 100-session rehearsal each used a separate database.

| Cumulative sessions | New sessions | HTTP successes / attempts | Peer / seed executions | Cancellations / bids | Peak sessions / HTTP | p50 / p95 / p99 (ms) | Requests/s | Seconds |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 1,000 | 6,110 / 6,110 | 250 / 500 | 1,000 / 100 | 100 / 8 | 3.9 / 14.8 / 41.8 | 968.7 | 6.31 |
| 10,000 | 9,000 | 54,990 / 54,990 | 2,250 / 4,500 | 9,000 / 900 | 200 / 16 | 10.3 / 25.7 / 42.6 | 1,211.9 | 45.37 |
| 50,000 | 40,000 | 244,400 / 244,400 | 10,000 / 20,000 | 40,000 / 4,000 | 300 / 24 | 17.8 / 36.9 / 48.8 | 1,203.6 | 203.05 |
| 100,000 | 50,000 | 305,500 / 305,500 | 12,500 / 25,000 | 50,000 / 5,000 | 400 / 32 | 26.4 / 49.6 / 70.9 | 1,112.7 | 274.56 |

Across all 611,000 requests, p50 was **20.9 ms**, p95 **44.6 ms** and p99 **64.4 ms**. The maximum was 2,159.8 ms. Active measurement windows totaled 529.29 seconds, averaging 1,154.4 requests/s and 188.9 completed sessions/s. The first measurement window began at 19:45:33 UTC and the last interval ended at 19:55:01 UTC. Including the pauses between checkpoints, elapsed time was 568.53 seconds and throughput was 1,074.7 requests/s.

The highest interval throughput was 1,211.9 requests/s with 16 HTTP workers. At 32 workers with a larger database, throughput was 1,112.7 requests/s and interval p95 reached 49.6 ms. SQLite serializes write transactions. Worker count and database size both increased, so this run cannot attribute the plateau to either factor alone.

## Credit reconciliation

The auditor read the persisted database independently of the HTTP client. It checked each trader’s balance, shares and open orders, the funded desk’s holdings, both legs of every binary pair, committed action IDs, resulting portfolios and the trade tape. Open positions at the end remained backed by escrow. The broker bid was an indication on a fictional placement, with no transfer from the trading balance.

| Ledger component | Opening paper credits | Closing cash, reserves and escrow |
| --- | ---: | ---: |
| Shared market traders | 1,000,000,000.00 | 999,949,500.00 |
| Shared seed desks and binary escrow | 15,000,000.00 | 15,050,500.00 |
| Separate private Mesa accounts | 1,000,000,000.00 | 1,000,000,000.00 |
| Automatic practice desks and escrow | 14,000,000.00 | 14,000,000.00 |
| **Total** | **2,029,000,000.00** | **2,029,000,000.00** |

The shared traders spent 50,500.00 paper credits. The funded desks received 25,500.00 and the remaining 25,000.00 backed newly issued binary pairs. Total opening and closing balances differed by **0 cents**.

## What each simulated trader did

One browser-equivalent HTTP cookie identified each trader. Every trader created a fresh session, read the shared opening order book, submitted a trade, posted a separate three-share order at one cent, cancelled it, and checked the final portfolio. Every tenth trader also indicated $300,000 at 3.50% on the fictional broker placement. The client required the placement to show $1 million fully indicated and a $32,500 annual premium.

Each room had 100 traders. Twenty-five bought Yes at 50¢ as makers and 25 other traders bought No at 50¢, creating 25 peer executions. The remaining 50 bought Yes at 51¢ from the funded seed desk. Each session finished with one share and zero reserved cash. One trader per room published the event. These were open markets at the end of the benchmark; it measured trading, cancellation and broker bidding. The [reviewer tour](REVIEWER-TOUR.md) separately exercises settlement.

The four checkpoints used the same database and disjoint session IDs. We paused admissions after each interval for a read-only SQLite snapshot and independent audit. The generator ran a closed workload with 8, 16, 24 and 32 HTTP workers and 1, 2, 3 and 4 overlapping rooms respectively. A simulated session remained active between its first admission request and its last validated portfolio read. An in-flight request covered one HTTP exchange on the generator. Pauses within a room while makers and takers waited for each other count toward session concurrency.

Latency uses exact nearest-rank percentiles over individual request attempts. The interval spans dispatch to completion of the response read on the generator. Semantic validation determines whether the request counts as successful. The cumulative percentiles pool the individual observations from all four intervals. Throughput includes timing, serialization and transport through the tunnel. Control challenges, database audits, HTTP health checks, image builds and test setup are outside the application request count.

## Environment and release

The target ran one Rust server in one Docker container on a dedicated Linux AMD64 EC2 Spot instance, a c7i.2xlarge with 8 vCPUs, 16 GiB RAM and an 80 GiB gp3 disk. The Python standard-library generator ran on a separate c7i.xlarge with 4 vCPUs, 8 GiB RAM and a 24 GiB gp3 disk in the same availability zone. The API was bound to target loopback. A private SSH connection carried the generator traffic. A signed challenge bound each cohort leader’s new cookie to a row in that target’s test database. Both machines had a three-hour termination timer.

The starting public release admitted 120 new sessions in its default profile and returned HTTP 429 for request 121. The diagnostic stopped there after 0.414 seconds. Its failed request is reported separately from the timed ramp. The [measured engine revision](https://github.com/ScalperhuBhai/lineholt/commit/a28c05ce6efeea3c7e757bb2c1997adb254b6b36) adds an explicit extended profile with limits of 120,000 retained sessions, 20,000 new sessions per rolling minute and 1,200 rooms. The default profile retains its original limits. Both profiles enforce the same per-user accounting and trading rules. The server used SQLite WAL. Cargo formatting, Clippy and all 20 Rust tests passed on the temporary target before the timed test, including the randomized conservation test. A 100-session rehearsal on a separate database also passed.

The production site received no benchmark traffic. This result describes simulated API clients across 1,000 books on one target. It does not establish capacity for a single heavily contended book, geographically distributed browsers or real-money activity.

The target Docker image ID was `sha256:dedf4ab4623c9f2f1c53f6a5c788574a60ddbefb4ff356c5c4991793ce0f7318`. The first two audits used the [initial audit source](https://github.com/ScalperhuBhai/lineholt/blob/8c17913870671aa626449ade73f2ecf877938a6d/tests/load100k_audit.py). The remaining two used the [expanded auditor](../tests/load100k_audit.py), which additionally checked cancelled order IDs individually and reconciled each automatic practice room. The same generator and engine served all four checkpoints.

Both Spot instances ran for approximately 15 minutes including setup and verification. EC2 confirmed termination of both instances and removal of their root disks and dedicated security group. Estimated infrastructure cost before credits was **$0.06** for compute, the two gp3 volumes and two public IPv4 addresses during the job. The estimate uses the recorded Spot rates for the target and generator, $0.1359/h and $0.0687/h. AWS billing can differ through rounding, data transfer, credits or taxes. [Storage pricing](https://aws.amazon.com/ebs/pricing/) · [Public IPv4 pricing](https://aws.amazon.com/vpc/pricing/)

## Repeat on disposable machines

Use two dedicated machines with the repository checked out. The target needs Docker, Python 3, Git and OpenSSH. The generator needs Python 3 and OpenSSH. Choose a fresh run ID of up to 32 ASCII letters, digits and hyphens. Generate a random key with `python3 -c 'import secrets; print(secrets.token_hex(32))'` and transfer it privately to both machines as `LINEHOLT_LOAD_TOKEN`. Pass the same `RUN_ID` to the client and guard. Each repetition needs its own empty database.

On the target, from a checkout containing the benchmark tools, build the measured engine and start a loopback-only container. The following example uses a new named Docker volume.

```sh
git archive a28c05ce6efeea3c7e757bb2c1997adb254b6b36 | docker build -t lineholt-measured -
VOLUME="lineholt-benchmark-$RUN_ID"
if docker volume inspect "$VOLUME" >/dev/null 2>&1; then echo "Choose an unused run volume"; exit 1; fi
docker volume create "$VOLUME"
LOOPBACK=$(getent ahostsv4 localhost | awk 'NR == 1 {print $1}')
docker run -d --name "$VOLUME" --read-only --cap-drop ALL --security-opt no-new-privileges \
  --tmpfs /tmp --publish "$LOOPBACK:8080:8080" --env LINEHOLT_CAPACITY=extended \
  --mount "type=volume,src=$VOLUME,dst=/app/data" lineholt-measured
DB="$(docker volume inspect -f '{{.Mountpoint}}' "$VOLUME")/lineholt.sqlite3"
sudo --preserve-env=LINEHOLT_LOAD_TOKEN python3 tests/load100k_guard.py "$DB" --run-id "$RUN_ID"
```

On the generator, point the SSH tunnel at the **private SSH destination of that disposable target**. The client only connects to its two fixed local ports and checks the target’s proof before trading.

```sh
ssh -fNT -o ExitOnForwardFailure=yes \
  -L localhost:18080:localhost:8080 -L localhost:18081:localhost:8081 "$LOAD_TARGET"
```

Run each row below as a separate interval with the displayed arguments. Complete the target-side audit before starting the next row. Keep the same running container and volume throughout.

| Cumulative checkpoint | First UID | Additional sessions | Workers | Rooms in flight |
| ---: | ---: | ---: | ---: | ---: |
| 1,000 | 0 | 1,000 | 8 | 1 |
| 10,000 | 1,000 | 9,000 | 16 | 2 |
| 50,000 | 10,000 | 40,000 | 24 | 3 |
| 100,000 | 50,000 | 50,000 | 32 | 4 |

For each row, substitute its five integers into the corresponding variables, then run the first command on the generator and the second on the target. Run the audit in a second shell with the same `DB` and `RUN_ID` as the guard. Copy each aggregate audit JSON to the generator.

```sh
python3 tests/load100k_client.py --run-id "$RUN_ID" --phase "$CHECKPOINT" --first "$FIRST" \
  --sessions "$ADDITIONAL" --workers "$WORKERS" --rooms-in-flight "$ROOMS" --out "gen-$CHECKPOINT"

sudo python3 tests/load100k_audit.py "$DB" --run-id "$RUN_ID" \
  --expected-sessions "$CHECKPOINT" --output "audit-$CHECKPOINT.json"
```

Merge the results on the generator. This checks each session’s request sequence, deduplicates its cookie fingerprint, recomputes peak concurrency and latency from individual observations, and compares the generator’s counts with changes in the audited database.

```sh
python3 tests/load100k_report.py --run-id "$RUN_ID" --require-full \
  --step audit-1000.json gen-1000 --step audit-10000.json gen-10000 \
  --step audit-50000.json gen-50000 --step audit-100000.json gen-100000 \
  --output load-summary.json
```

Save the aggregate report and evidence before terminating the two disposable machines. The per-request and per-session traces are compressed CSV files. Each generator directory also contains a room list and a step summary. The public JSON records their SHA-256 digests. Raw cookie values are excluded from these files.

## Peak concurrent simulated sessions

**10,000 distinct simulated traders stayed active through the same 60-second hold.** At that level, 120,000 of 120,000 scheduled application operations passed. The error rate was 0.000%, below the 1% criterion. This was the largest population in the requested range. Request p95 was **20.3 ms** from dispatch, or **21.5 ms** from the scheduled time. Up to **124 HTTP requests** were in flight together. [Raw peak summary and audit results](peak-concurrency-summary.json)

| Scheduled traders | Attempt | Sustained traders | Validated / scheduled slots | Slot errors | p95 dispatch / from due (ms) | Peak HTTP in flight |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 500 | 1 | 500 | 6,000 / 6,000 | 0.000% | 41.3 / 41.9 | 8 |
| 1,000 | 1 | 1,000 | 12,000 / 12,000 | 0.000% | 21.8 / 22.7 | 8 |
| 2,500 | 1 | 2,500 | 30,000 / 30,000 | 0.000% | 12.4 / 13.3 | 12 |
| 5,000 | 1 | 5,000 | 60,000 / 60,000 | 0.000% | 10.3 / 11.1 | 53 |
| 7,500 | 1 | 7,500 | 90,000 / 90,000 | 0.000% | 12.9 / 13.9 | 128 |
| 10,000 | 1 | 10,000 | 120,000 / 120,000 | 0.000% | 20.3 / 21.5 | 124 |

Each visitor had a distinct authenticated session, a private seeded Mesa order book and one scheduled operation every five seconds. Schedules were staggered across visitors. The generator allowed at most 128 application requests in flight and measured queueing from the original due time. A visitor read the book, posted a fully backed three-share Yes bid at 1¢, cancelled it and checked the portfolio. Once per stage, during the common hold, each visitor was scheduled to buy one Yes share at 42¢ from the seed desk. A fully verified participant had the successful seed fill and completed order/cancel workflows. Enrollment, warmup, cooldown and audits are outside the table's measured hold. The activity count measures simulated traders. HTTP concurrency is measured separately from overlapping request intervals.

The activity check joins successive validated responses from the same visitor only when they occur at most ten seconds apart. The headline counts the **same** verified identities whose intervals cover the entire hold. The report also records the instantaneous minimum and maximum active population, time at the nominal target, actual HTTP overlap, scheduler delay, and request failure classes. It counts missed or skipped slots as failures. Nearest-rank latency covers attempted requests, including failed attempts with durations. Slots never sent have no response latency.

At the strongest qualifying level, the generator validated **2,000.0 operations/s** across 10,000 visitors with verified in-hold fills. Across the entire ramp, the highest HTTP overlap was 128 at the 7,500-trader level. The SQLite check independently compared cookie fingerprints, command IDs, payload digests, executed seed inventory, wallet cash and outstanding reservations. The private seed book records the 42¢ proceeds through the matched inventory change. After the last stage, visitor cash plus inferred seed proceeds equaled the full opening allocation, a difference of **0 paper cents**, with 0 outstanding orders. The separate 100,000-session run above measured trading between visitors in shared books.

This run used the [public engine revision](https://github.com/ScalperhuBhai/lineholt/commit/5605e07513181940b1adef51471a3a2545aa7dd7), a fresh c7i.2xlarge Docker target and a separate c7i.xlarge generator in the same availability zone. Its Rust sources, Dockerfile and dependency lockfile match the earlier 100,000-session engine. Both systems reported synchronized clocks. The API was reachable through the dedicated target's loopback tunnel. The generator checked a signed challenge against the target database before loading it. No production endpoint received benchmark traffic.

Estimated cost for this peak test was **$0.08 before credits**, including Spot compute, gp3 storage and public addresses. Both instances were terminated, their root disks were removed and the dedicated security group was deleted. [AWS storage pricing](https://aws.amazon.com/ebs/pricing/) · [AWS public IPv4 pricing](https://aws.amazon.com/vpc/pricing/)

### Repeat the peak test

Use two dedicated machines and a fresh database with the extended profile. Use a new run ID for each independent benchmark. Follow the loopback-only Docker and private tunnel setup above, building the engine revision listed for this peak run. The target runs the same signed database guard. The generator uses Python 3.10 or later and its standard library. Set the same private `LINEHOLT_LOAD_TOKEN` and `RUN_ID` on the two machines. The benchmark only connects to the fixed local forward ports. Enroll a unique cookie for each virtual trader on the generator.

```sh
umask 077
python3 tests/peak_sessions.py enroll --run-id "$RUN_ID" --state private-state --users 10000 --rate 80
```

For each candidate, set `N` to its population and use an empty output directory. Keep all credentials in the generator's private state directory. Run the stage on the generator, then transfer only the timing artifacts to the target for its read-only audit. Capture the audit before the next stage changes the database.

```sh
python3 tests/peak_sessions.py stage --run-id "$RUN_ID" --state private-state \
  --users "$N" --attempt 1 --period 5 --hold 60 --connections 128 --out "level-$N"
```

On the target, with `DB` pointing to the running container’s SQLite database, audit the state at each checkpoint. Copy each audit JSON back to the generator.

```sh
sudo python3 tests/peak_audit.py --database "$DB" --run-id "$RUN_ID" \
  --users "$N" --attempt 1 --summary "level-$N/step.json" \
  --requests "level-$N/requests.csv.gz" --sessions "level-$N/sessions.csv.gz" \
  --output "audit-$N.json"
```

On the generator, supply one `--stage` pair for each candidate actually measured. The report recomputes the error rates, latency and activity intervals, and joins them to the matching database audit.

```sh
python3 tests/peak_report.py --run-id "$RUN_ID" \
  --stage level-500 audit-500.json --stage level-1000 audit-1000.json \
  --stage level-2500 audit-2500.json --stage level-5000 audit-5000.json \
  --stage level-7500 audit-7500.json --stage level-10000 audit-10000.json \
  --output peak-report.json
```
