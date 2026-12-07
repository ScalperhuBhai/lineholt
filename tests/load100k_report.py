"""Combine consecutive load-generator intervals and independent SQLite audits."""

import argparse
from array import array
from collections import Counter
import csv
import gzip
import hashlib
import json
import re
from pathlib import Path
import sys
import tempfile


RAMP_TARGETS = (1_000, 10_000, 50_000, 100_000)
AUDIT_COUNTERS = (
    "uniqueSessions", "traderSessions", "peerMatchedTrades", "peerMatchedShares",
    "seedMatchedTrades", "cancellations", "placements",
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def natural(value, name):
    require(type(value) is int and value >= 0, f"{name} must be a nonnegative integer")
    return value


def load_json(path):
    with path.open(encoding="utf-8") as stream:
        return json.load(stream)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def percentile_summary(histogram):
    """Nearest rank over the whole set, including failed HTTP attempts."""
    total = sum(histogram.values())
    result = {"samples": total, "p50": None, "p95": None, "p99": None, "max": None}
    if not total:
        return result
    seen = 0
    for duration, count in sorted(histogram.items()):
        seen += count
        for rank in (50, 95, 99):
            key = f"p{rank}"
            if result[key] is None and seen * 100 >= rank * total:
                result[key] = duration
    result["max"] = max(histogram)
    return result


def audit_evidence(path, run_id, target, previous):
    record = load_json(path)
    require(record.get("schema") == "lineholt.load-audit.v1", "unsupported database audit schema")
    require(record.get("runId") == run_id, "database audit runId differs")
    require(record.get("expectedSessions") == target, "database audit target differs")
    require(type(record.get("ok")) is bool, "database audit result is missing")
    delta = {}
    for key in AUDIT_COUNTERS:
        value = natural(record.get(key), f"audit.{key}")
        delta[key] = value - previous.get(key, 0)
    money = record["creditConservation"]
    initial = natural(money["initialCents"], "initialCents")
    final = natural(money["finalCents"], "finalCents")
    require(type(money.get("deltaCents")) is int and money["deltaCents"] == final - initial,
            "database audit credit difference disagrees with its balances")
    problems = []
    checks = record.get("checks", {})
    if (not record["ok"] or not checks or not all(value is True for value in checks.values())
            or any(record.get("failureCounts", {}).values())):
        problems.append("Database audit failed")
    if record["uniqueSessions"] != target or record["traderSessions"] != target:
        problems.append("Database membership or trading count differs from ramp target")
    if money["deltaCents"]:
        problems.append("Database credit conservation failed")
    if any(change < 0 for change in delta.values()):
        problems.append("A cumulative database counter decreased")
    return record, delta, problems


class Timing:
    """Same-clock interval endpoints, compact even for the final ramp."""
    def __init__(self):
        self.starts = array("q")
        self.ends = array("q")

    def record(self, start, end):
        require(0 <= start < end, "event has an empty or reversed interval")
        self.starts.append(start)
        self.ends.append(end)

    def peak(self):
        ends = iter(sorted(self.ends))
        next_end = next(ends, None)
        peak = active = 0
        for start in sorted(self.starts):
            # Half-open intervals: an old request ending now has already left.
            while next_end is not None and next_end <= start:
                active -= 1
                next_end = next(ends, None)
            active += 1
            peak = max(peak, active)
        return peak


class Counts:
    def __init__(self):
        self.requests = self.ok = self.sessions = self.completed = 0
        self.statuses = Counter()
        self.operations = Counter()
        self.failed_operations = Counter()
        self.latencies = Counter()

    def merge(self, other):
        for name in ["requests", "ok", "sessions", "completed"]:
            setattr(self, name, getattr(self, name) + getattr(other, name))
        for key in ["statuses", "operations", "failed_operations", "latencies"]:
            getattr(self, key).update(getattr(other, key))

    def report(self):
        times = percentile_summary(self.latencies)
        latency = {key: value / 1_000_000 if value is not None else None
                   for key, value in times.items() if key != "samples"}
        return {
            "sessionsStarted": self.sessions,
            "sessionsCompleted": self.completed,
            "requests": self.requests,
            "successfulRequests": self.ok,
            "failedRequests": self.requests - self.ok,
            "http200": self.statuses[200],
            "httpStatusCounts": dict(sorted(self.statuses.items())),
            "operationCounts": dict(sorted(self.operations.items())),
            "failedOperations": dict(sorted(self.failed_operations.items())),
            "requestLatencyMs": {"samples": times["samples"], **latency},
        }


def rows(path, columns):
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", encoding="utf-8", newline="") as stream:
        reader = csv.DictReader(stream)
        require(reader.fieldnames and set(columns) <= set(reader.fieldnames),
                f"{path.name} has missing columns")
        yield from reader


def flag(row, name):
    require(row[name] in ("0", "1"), f"invalid {name} flag")
    return int(row[name])


def read_generator(directory, run_id, target, request_timing, session_timing, cookies, room_ids):
    files = {name: directory / name for name in
             ("step.json", "requests.csv.gz", "sessions.csv.gz", "rooms.csv")}
    meta = load_json(files["step.json"])
    require(meta["run_id"] == run_id, "generator run_id differs")
    require(str(meta["phase"]) == str(target), "generator phase differs")
    first = natural(meta["first_uid"], "first_uid")
    count = natural(meta["target_sessions"], "target_sessions")
    require(count > 0, "empty generator UID range")
    start = natural(meta["start_ns"], "invocation start_ns")
    end = natural(meta["end_ns"], "invocation end_ns")
    require(end > start, "invalid invocation time range")
    problems = []
    metrics = Counts()
    sessions = {}
    request_spans = {}
    successful_ops = {}
    cookie_count = 0

    for row in rows(files["sessions.csv.gz"], ("uid", "start_ns", "end_ns", "completed", "cookie_sha256")):
        uid, begin, finish = (int(row[key]) for key in ("uid", "start_ns", "end_ns"))
        require(first <= uid < first + count and uid not in sessions, "session UID outside its shard or duplicated")
        require(start <= begin < finish <= end, "session interval outside invocation")
        session_timing.record(begin, finish)
        metrics.sessions += 1
        done = flag(row, "completed")
        sessions[uid] = (begin, finish, done)
        metrics.completed += done
        cookie = row["cookie_sha256"]
        if cookie:
            require(re.fullmatch(r"[0-9a-f]{64}", cookie), "invalid cookie fingerprint")
            if cookie in cookies:
                problems.append("Cookie fingerprint reused between sessions")
            else:
                cookies.add(cookie)
                cookie_count += 1
        elif done:
            problems.append("A completed session has no cookie fingerprint")

    for row in rows(files["requests.csv.gz"], ("uid", "op", "start_ns", "end_ns", "status", "ok")):
        uid, begin, finish, status = (int(row[key]) for key in ("uid", "start_ns", "end_ns", "status"))
        require(first <= uid < first + count, "request UID outside its shard")
        require(start <= begin < finish <= end, "request interval outside invocation")
        require(status == 0 or 100 <= status <= 599, "invalid recorded HTTP status")
        ok = flag(row, "ok")
        require(not ok or 200 <= status < 300, "failed HTTP status marked successful")
        op = row["op"]
        require(re.fullmatch(r"[A-Za-z0-9_.-]{1,80}", op), "unexpected operation label")
        request_timing.record(begin, finish)
        metrics.requests += 1
        metrics.ok += ok
        metrics.statuses[status] += 1
        metrics.operations[op] += 1
        if ok:
            successful_ops.setdefault(uid, []).append(op)
        else:
            metrics.failed_operations[op] += 1
        metrics.latencies[finish - begin] += 1
        previous = request_spans.get(uid, (begin, finish))
        request_spans[uid] = (min(begin, previous[0]), max(finish, previous[1]))

    for uid, (begin, finish) in request_spans.items():
        scope = sessions.get(uid)
        if scope is None or begin < scope[0] or scope[1] < finish:
            problems.append("Request emitted outside its recorded session lifetime")
            break
    ranges = []
    for row in rows(files["rooms.csv"], ("first_uid", "count", "room_id")):
        room_first, size, room = int(row["first_uid"]), int(row["count"]), row["room_id"]
        require(size > 0 and first <= room_first < room_first + size <= first + count,
                "room membership outside its invocation range")
        if room in room_ids or not room:
            problems.append("Room identifier missing or reused across cohorts")
        room_ids.add(room)
        ranges.append((room_first, room_first + size))
    next_uid = first
    for begin, finish in sorted(ranges):
        if begin != next_uid:
            problems.append("Published room cohorts have a UID gap or overlap")
        next_uid = finish
    if next_uid != first + count:
        problems.append("Published cohorts do not cover target sessions")
    leads = {begin for begin, _ in ranges}
    for uid, (_, _, completed) in sessions.items():
        if not completed:
            continue
        expected = ["session"]
        if uid in leads:
            expected.append("publish")
        expected += ["read_book", ("peer_maker", "peer_taker", "seed_trade", "seed_trade")[uid % 4],
                     "rest", "cancel"]
        if uid % 10 == 0:
            expected.append("placement")
        expected.append("portfolio")
        if successful_ops.get(uid, []) != expected:
            problems.append("Completed session is missing its required operation sequence")
            break
    counters = {"requests": metrics.requests, "http_200": metrics.statuses[200],
                "failures": metrics.requests - metrics.ok, "completed_sessions": metrics.completed}
    for key, value in counters.items():
        if meta.get(key) != value:
            problems.append(f"Generator summary {key} differs from raw timing rows")
    if metrics.sessions != count or metrics.completed != count or cookie_count != count:
        problems.append("Target sessions were not all distinct and completed")
    if metrics.requests != metrics.ok:
        problems.append("Request attempts failed")
    if meta.get("stop_reason"):
        problems.append("Generator stopped early")
    # Only serializable, non-sensitive measurements leave the private input directory.
    evidence = {"firstUid": first, "endUidExclusive": first + count,
                "distinctNewCookies": cookie_count, "publishedRooms": len(ranges),
                "startNs": start, "endNs": end, "workers": meta.get("workers"),
                "roomSize": meta.get("room_size"), "roomsInFlight": meta.get("rooms_in_flight"),
                "generatorFailures": meta.get("failures"),
                "instrumentedPeakRequests": meta.get("peak_requests"),
                "instrumentedPeakSessions": meta.get("peak_sessions"),
                "peerTrades": natural(meta["peer_trades"], "peer_trades"),
                "seedTrades": natural(meta["seed_trades"], "seed_trades"),
                "placementBids": natural(meta["placement_bids"], "placement_bids"),
                "fileSha256": {name: sha256(path) for name, path in files.items()}}
    return metrics, evidence, list(dict.fromkeys(problems))


def rates(metrics, nanoseconds):
    seconds = nanoseconds / 1_000_000_000
    return {"seconds": round(seconds, 9),
            "requestsPerSecond": round(metrics.requests / seconds, 3),
            "completedSessionsPerSecond": round(metrics.completed / seconds, 3)}


def summarize(run_id, checkpoints, targets=RAMP_TARGETS):
    require(0 < len(checkpoints) <= len(targets), "supply one checkpoint per consecutive ramp step")
    cookies, room_ids = set(), set()
    total = Counts()
    active_ns = run_start = previous_end = previous_target = 0
    peak_requests = peak_sessions = 0
    previous_audit = {}
    steps, failures = [], []
    multi_clock = False
    for target, block in zip(targets, checkpoints):
        audit_file, *generators = map(Path, block)
        require(generators, "each checkpoint needs an audit and at least one generator directory")
        multi_clock |= len(generators) > 1
        requests, sessions = Timing(), Timing()
        interval = Counts()
        evidence, issues = [], []
        for directory in generators:
            counts, shard, errors = read_generator(directory, run_id, target, requests, sessions, cookies, room_ids)
            interval.merge(counts)
            evidence.append(shard)
            issues.extend(errors)
        evidence.sort(key=lambda part: part["firstUid"])
        next_uid = previous_target
        for shard in evidence:
            require(shard["firstUid"] == next_uid, "overlap, gap or repeated UID range across ramp inputs")
            next_uid = shard["endUidExclusive"]
        require(next_uid == target, "generator UID ranges do not span this ramp interval")
        start = min(part["startNs"] for part in evidence)
        end = max(part["endNs"] for part in evidence)
        require(start >= previous_end, "adjacent ramp checkpoints overlap in UTC")
        if not run_start:
            run_start = start
        previous_end = end
        active_ns += end - start
        audit, delta, errors = audit_evidence(audit_file, run_id, target, previous_audit)
        issues.extend(errors)
        for key, client_key in [("peerMatchedTrades", "peerTrades"),
                                ("seedMatchedTrades", "seedTrades"), ("placements", "placementBids")]:
            if delta[key] != sum(part[client_key] for part in evidence):
                issues.append(f"Database delta {key} differs from generator-confirmed count")
        if audit["uniqueSessions"] != len(cookies):
            issues.append("Database distinct sessions differ from distinct generator cookies")
        request_peak, session_peak = requests.peak(), sessions.peak()
        if len(evidence) == 1:
            own = evidence[0]
            for key, measured in [("instrumentedPeakRequests", request_peak),
                                  ("instrumentedPeakSessions", session_peak)]:
                if own[key] is not None and own[key] != measured:
                    issues.append(f"Generator {key} differs from swept timing intervals")
        peak_requests, peak_sessions = max(request_peak, peak_requests), max(session_peak, peak_sessions)
        total.merge(interval)
        failures.extend(f"{target}: {problem}" for problem in dict.fromkeys(issues))
        result = {
            "targetCumulativeSessions": target, "targetAdditionalSessions": target - previous_target,
            "generatorEvidence": evidence, "auditSha256": sha256(audit_file),
            "issues": list(dict.fromkeys(issues)), "ok": not issues,
            "interval": {**interval.report(), "startNs": start, "endNs": end,
                         "peakActiveRequests": request_peak, "peakActiveSessions": session_peak,
                         "throughput": rates(interval, end - start), "databaseDelta": delta},
            "cumulative": {**total.report(), "distinctSessionCookies": len(cookies),
                           "peakActiveRequests": peak_requests, "peakActiveSessions": peak_sessions,
                           "throughputActiveWindows": rates(total, active_ns),
                           "throughputIncludingPauses": rates(total, end - run_start)},
            "databaseAudit": audit,
        }
        steps.append(result)
        previous_target, previous_audit = target, audit
    return {
        "schema": "lineholt.load-report.v1", "runId": run_id,
        "ok": not failures, "allRampStepsPresent": len(checkpoints) == len(targets),
        "verifiedFullRun": len(checkpoints) == len(targets) and not failures,
        "timingMethod": {
            "latency": "Nearest rank of end_ns - start_ns for every attempted application request, including failures; milliseconds.",
            "concurrency": "Sweep half-open measured intervals; at equal timestamps an ending interval leaves before a starting interval enters.",
            "clock": ("UTC-aligned generator clocks; cross-host peaks are estimates bounded by clock alignment."
                      if multi_clock else "One generator clock per step; adjacent steps do not overlap."),
            "throughput": "Active windows include internal pacing. End-to-end rates also include time between checkpoints.",
            "seedAndPeerCounts": "Ledger counts are cumulative. Interval counts subtract the previous checkpoint, with a fresh database at the first.",
        },
        "issues": failures, "steps": steps,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--step", nargs="+", action="append", required=True, metavar="PATH",
                        help="checkpoint audit JSON followed by its generator directory or directories; repeat in ramp order")
    parser.add_argument("--output", type=Path, required=True, help="public summary JSON")
    parser.add_argument("--require-full", action="store_true", help="also fail when fewer than four checkpoints are supplied")
    args = parser.parse_args()
    try:
        require(re.fullmatch(r"[A-Za-z0-9_-]{1,100}", args.run_id), "invalid run ID")
        result = summarize(args.run_id, args.step)
        require(all(not path.is_file() or path.resolve() != args.output.resolve()
                    for paths in args.step for path in map(Path, paths)), "output cannot overwrite an input")
        require(all(args.output.resolve() != (Path(directory) / filename).resolve()
                    for block in args.step for directory in block[1:]
                    for filename in ("step.json", "requests.csv.gz", "sessions.csv.gz", "rooms.csv")),
                "output cannot overwrite generator evidence")
        with tempfile.NamedTemporaryFile("w", dir=args.output.parent, delete=False, encoding="utf-8") as output:
            temporary = Path(output.name)
            try:
                json.dump(result, output, ensure_ascii=False, indent=2)
                output.write("\n")
                output.close()
                temporary.replace(args.output)
            finally:
                temporary.unlink(missing_ok=True)
    except (OSError, ValueError, KeyError, TypeError, csv.Error) as error:
        parser.exit(2, f"Could not merge evidence: {error}\n")
    last = result["steps"][-1]
    print(f"{last['cumulative']['sessionsCompleted']:,} sessions completed; "
          f"{last['cumulative']['requests']:,} HTTP attempts; "
          f"{last['cumulative']['peakActiveRequests']:,} peak in-flight requests. "
          f"Full run verified: {result['verifiedFullRun']}.")
    return int(not result["ok"] or (args.require_full and not result["allRampStepsPresent"]))


if __name__ == "__main__":
    sys.exit(main())
