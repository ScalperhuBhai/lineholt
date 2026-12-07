"""Check the sustained trading population from paced request evidence and a SQLite audit."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys
import tempfile

from load100k_report import flag, load_json, natural, percentile_summary, require, rows, sha256


NS = 1_000_000_000
BASE_OPS = ("book", "order", "cancel", "portfolio")


def ns_to_ms(hist):
    result = percentile_summary(hist)
    return {key: value if key == "samples" or value is None else value / 1_000_000
            for key, value in result.items()}


def span_counts(changes, start, end):
    """Summarize a half-open hold window. Equal-time exits and arrivals share one boundary."""
    require(end > start, "invalid hold bounds")
    count = peak = 0
    previous = start
    durations = Counter()
    for at, delta in sorted(changes.items()):
        require(start <= at <= end, "overlap endpoint outside measured hold")
        if at > previous:
            durations[count] += at - previous
            peak = max(peak, count)
        count += delta
        require(count >= 0, "invalid overlap sequence")
        previous = at
    if previous < end:
        durations[count] += end - previous
        peak = max(peak, count)
    require(count == 0, "unclosed overlap intervals")
    require(sum(durations.values()) == end - start, "incomplete overlap timeline")
    return min(durations), peak, durations


def add_span(changes, begin, finish, start, end):
    first, last = max(begin, start), min(finish, end)
    if first < last:
        changes[first] += 1
        changes[last] -= 1


def active_spans(completions, max_gap):
    """A visitor is active only between successful application completions within the cadence bound."""
    times = sorted(set(completions))
    if not times:
        return
    begin = previous = times[0]
    for current in times[1:]:
        if current - previous > max_gap:
            if begin < previous:
                yield begin, previous
            begin = current
        previous = current
    if begin < previous:
        yield begin, previous


def longest_common_window(points, threshold, hold_start, hold_end):
    """Time at or above a concurrency threshold, allowing turnover between visitors."""
    if threshold <= 0:
        return None
    count = 0
    current_start = None
    best = None
    for at in sorted(set(points) | {hold_start, hold_end}):
        count += points[at]
        if count >= threshold and current_start is None:
            current_start = at
        elif count < threshold and current_start is not None:
            if best is None or at - current_start > best[1] - best[0]:
                best = (current_start, at)
            current_start = None
    if best is None:
        return None
    return {"startNs": best[0], "endNs": best[1], "seconds": (best[1] - best[0]) / NS}


def ratio(part, total):
    return round(100 * part / total, 6) if total else None


class Requests:
    def __init__(self):
        self.scheduled = self.attempted = self.ok = 0
        self.statuses = Counter()
        self.operations = Counter()
        self.issues = Counter()
        self.wire_latency = Counter()
        self.scheduled_latency = Counter()
        self.queue_delay = Counter()

    def record(self, op, due, begin, end, status, ok, error):
        self.scheduled += 1
        self.operations[op] += 1
        if begin is not None:
            self.attempted += 1
            self.statuses[status] += 1
            self.wire_latency[end - begin] += 1
            self.scheduled_latency[end - due] += 1
            self.queue_delay[begin - due] += 1
        if ok:
            self.ok += 1
        else:
            self.issues[error] += 1

    def summary(self, duration_ns):
        secs = duration_ns / NS
        return {
            "scheduled": self.scheduled, "attempted": self.attempted, "validated": self.ok,
            "droppedBeforeSend": self.scheduled - self.attempted,
            "failedAttempts": self.attempted - self.ok, "failedSlots": self.scheduled - self.ok,
            "errorPctOfScheduled": ratio(self.scheduled - self.ok, self.scheduled),
            "errorPctOfAttempted": ratio(self.attempted - self.ok, self.attempted),
            "offeredPerSecond": round(self.scheduled / secs, 3),
            "attemptedPerSecond": round(self.attempted / secs, 3),
            "validatedPerSecond": round(self.ok / secs, 3),
            "attemptLatencyMs": ns_to_ms(self.wire_latency),
            "scheduledToResponseMs": ns_to_ms(self.scheduled_latency),
            "schedulerDelayMs": ns_to_ms(self.queue_delay),
            "operationCounts": dict(sorted(self.operations.items())),
            "httpStatusCounts": dict(sorted(self.statuses.items())),
            "failureClasses": dict(sorted(self.issues.items())),
        }


def safe_failure(value, status):
    """Keep raw error bodies and transport details in private evidence."""
    if value in {"scheduler_drop", "dependency_skip", "interrupted", "transport", "timeout", "semantic", "http", "missing_evidence"}:
        return value
    if status == 0:
        return "transport_or_client_failure"
    return "http_failure" if not 200 <= status < 300 else "validation_failure"


def audit_stage(path, meta, stage_digest):
    record = load_json(path)
    require(record.get("schema") == "lineholt.peak-audit.v1", "unsupported peak database audit")
    require(record.get("runId") == meta["run_id"], "database audit run ID differs")
    require(record.get("users") == meta["users"], "database audit stage population differs")
    require(record.get("attempt") == meta["attempt"], "database audit attempt differs")
    require(record.get("stepSha256") == stage_digest, "database audit was produced from a different step.json")
    activity = record.get("activity")
    require(isinstance(activity, dict) and activity.get("holdStartNs") == meta["hold_start_ns"]
            and activity.get("holdEndNs") == meta["hold_end_ns"], "audit hold window differs")
    checks = record["checks"]
    money = record["creditConservation"]
    require(isinstance(checks, dict) and checks, "missing database checks")
    require(money["finalCents"] - money["initialCents"] == money["deltaCents"], "audit credit arithmetic differs")
    valid = (record.get("ok") is True and all(v is True for v in checks.values())
             and not any(record["failureCounts"].values()) and money["deltaCents"] == 0)
    valid = (valid and record.get("verifiedSessionManifest") is True
             and isinstance(record.get("clientComparison"), dict)
             and record["clientComparison"]["confirmedMissingFromDatabase"] == 0)
    return record, valid


def read_stage(directory, audit_file, run_id):
    step_file = directory / "step.json"
    request_file = directory / "requests.csv.gz"
    actor_file = directory / "sessions.csv.gz"
    meta = load_json(step_file)
    require(meta["run_id"] == run_id, "generator run ID differs")
    population = natural(meta["users"], "users")
    attempt = natural(meta["attempt"], "attempt")
    cycles = natural(meta["total_cycles"], "total_cycles")
    period = natural(meta["period_ns"], "period_ns")
    stage_start = natural(meta["stage_start_ns"], "stage_start_ns")
    start, end = meta["hold_start_ns"], meta["hold_end_ns"]
    require(population > 0 and period > 0 and attempt > 0, "invalid stage configuration")
    require(start == stage_start + 8 * period and end - start == meta["hold_ns"], "hold differs from schedule")
    hold_cycles = (end - start) // (4 * period)
    require(end > start and (end - start) % (4 * period) == 0 and cycles == hold_cycles + 3,
            "stage must have two warmup cycles, an integral measured hold and one tail cycle")
    require(meta["max_gap_ns"] == 2 * period and meta["deadline_ns"] == period, "unexpected activity or issue deadline")

    def expected_op(cycle, slot):
        return "fill" if cycle == 2 and slot == 0 else BASE_OPS[slot]

    def due_at(uid, cycle, slot):
        return stage_start + uid * (4 * period) // population + (4 * cycle + slot) * period

    raw = [None] * (population * cycles * 4)
    for row in rows(request_file, ("uid", "cycle", "op", "due_ns", "start_ns", "end_ns", "status", "ok", "error")):
        uid, cycle = int(row["uid"]), int(row["cycle"])
        require(0 <= uid < population and 0 <= cycle < cycles, "request UID or cycle outside schedule")
        op = row["op"]
        slot = 0 if op == "fill" else BASE_OPS.index(op)
        require(op == expected_op(cycle, slot), "request operation differs from schedule")
        require(int(row["due_ns"]) == due_at(uid, cycle, slot), "request due time differs from schedule")
        index = (uid * cycles + cycle) * 4 + slot
        require(raw[index] is None, "duplicate scheduled opportunity in raw evidence")
        ok = flag(row, "ok")
        status = int(row["status"])
        require(status == 0 or 100 <= status <= 599, "invalid response status")
        if row["start_ns"]:
            begin, finish = int(row["start_ns"]), int(row["end_ns"])
            require(begin < finish and (not ok or 200 <= status < 300), "invalid attempted HTTP result")
        else:
            require(not row["end_ns"] and not ok and status == 0, "invalid skipped HTTP result")
            begin = finish = None
        failure = "" if ok else safe_failure(row["error"], status)
        raw[index] = (begin, finish, status, ok, failure)

    actors = {}
    fingerprints = Counter()
    for row in rows(actor_file, ("uid", "cookie_sha256", "planned", "attempted", "validated",
                                "complete_cycles", "hold_cycles", "hold_validated", "covered")):
        uid = int(row["uid"])
        require(0 <= uid < population and uid not in actors, "invalid or duplicate session identity row")
        digest = row["cookie_sha256"]
        require(not digest or re.fullmatch(r"[a-f0-9]{64}", digest), "invalid cookie fingerprint")
        if digest:
            fingerprints[digest] += 1
        actors[uid] = row

    observed, http_intervals = Counter(), Counter()
    all_slots, measured = Requests(), Requests()
    sustained = qualifying = fill_in_hold = eligible_orders = 0
    missing = reported_mismatches = late_dispatches = 0
    wire_starts = wire_ends = 0
    dispatch_window_latency = Counter()
    fill_ok_total = duplicate_cookies = 0
    min_cycles = max(1, hold_cycles - 1)
    for uid in range(population):
        times = []
        attempted = validated = measured_full_cycles = completed_cycles = physically_measured_ok = 0
        preceding_end = 0
        fully_in_hold_fill = False
        for cycle in range(cycles):
            all_valid = wholly_measured = True
            for slot in range(4):
                due, op = due_at(uid, cycle, slot), expected_op(cycle, slot)
                sample = raw[(uid * cycles + cycle) * 4 + slot]
                if sample is None:
                    missing += 1
                    sample = (None, None, 0, 0, "missing_evidence")
                begin, finish, status, ok, failure = sample
                all_slots.record(op, due, begin, finish, status, ok, failure)
                if start <= due < end:
                    measured.record(op, due, begin, finish, status, ok, failure)
                    if begin is not None and begin > due + period:
                        late_dispatches += 1
                if begin is not None:
                    require(begin >= preceding_end, "overlapping physical requests for one simulated visitor")
                    preceding_end = finish
                    attempted += 1
                    if start <= begin < end:
                        wire_starts += 1
                        dispatch_window_latency[finish - begin] += 1
                    wire_ends += int(start <= finish < end)
                    add_span(http_intervals, begin, finish, start, end)
                if not ok:
                    all_valid = wholly_measured = False
                else:
                    validated += 1
                    times.append(finish)
                    in_hold = start <= begin < finish < end
                    physically_measured_ok += int(in_hold)
                    wholly_measured &= in_hold
                    if op == "fill":
                        fill_ok_total += 1
                        fully_in_hold_fill = in_hold
            completed_cycles += int(all_valid)
            measured_full_cycles += int(wholly_measured)
        actor = actors.get(uid)
        if actor is None:
            continue
        spans = list(active_spans(times, 2 * period))
        covered = any(begin <= start and finish >= end for begin, finish in spans)
        if any(int(actor[k]) != v for k, v in [("planned", 4 * cycles), ("attempted", attempted),
                                                ("validated", validated), ("complete_cycles", completed_cycles),
                                                ("hold_cycles", measured_full_cycles),
                                                ("hold_validated", physically_measured_ok), ("covered", int(covered))]):
            reported_mismatches += 1
        digest = actor["cookie_sha256"]
        if not digest or fingerprints[digest] != 1:
            duplicate_cookies += int(bool(digest))
            continue
        if fully_in_hold_fill:
            fill_in_hold += 1
        if measured_full_cycles >= min_cycles:
            eligible_orders += 1
        if not fully_in_hold_fill or measured_full_cycles < min_cycles:
            continue
        qualifying += 1
        for begin, finish in spans:
            add_span(observed, begin, finish, start, end)
            if begin <= start and finish >= end:
                sustained += 1
    floor, peak, durations = span_counts(observed, start, end)
    _, peak_http, _ = span_counts(http_intervals, start, end)
    longest_peak = longest_common_window(observed, peak, start, end)
    file_hashes = {p.name: sha256(p) for p in (step_file, request_file, actor_file)}
    audit, audit_ok = audit_stage(audit_file, meta, file_hashes["step.json"])
    issues = []
    if missing:
        issues.append("Missing raw scheduled opportunities")
    if len(actors) != population:
        issues.append("Missing session evidence")
    if duplicate_cookies:
        issues.append("A cookie was attributed to multiple scheduled visitors")
    if reported_mismatches:
        issues.append("Generator session summaries differ from raw request evidence")
    if not audit_ok:
        issues.append("Database audit, identity comparison or credit reconciliation failed")
    totals = meta["metrics"]
    for field, value in (("hold_planned", measured.scheduled), ("hold_validated_slots", measured.ok),
                         ("hold_failed_slots", measured.scheduled - measured.ok),
                         ("attempted", all_slots.attempted), ("validated", all_slots.ok),
                         ("hold_verified_fills", fill_in_hold)):
        if totals.get(field, 0) != value:
            issues.append(f"Generator {field} differs from reconstructed raw evidence")
    if meta.get("hold_peak_requests") != peak_http:
        issues.append("Instrumented HTTP peak differs from swept request intervals")
    if audit["fillSessions"] < fill_ok_total or audit["commands"]["seedFills"] < fill_ok_total:
        issues.append("More validated client fills than committed one-share fills")
    if audit["activity"]["possibleWindowFillSessions"] < fill_in_hold:
        issues.append("In-hold client fills exceed the database time-window upper bound")
    if audit["activeTraderSessions"] < qualifying:
        issues.append("More qualifying traders than distinct database writers")
    # Committed writes can exceed acknowledged writes after transport or response validation failures.
    errors = measured.scheduled - measured.ok
    eligible = not issues and sustained > 0 and 100 * errors < measured.scheduled
    summary = measured.summary(end - start)
    seconds = (end - start) / NS
    summary.update({"physicalDispatchesInWindow": wire_starts, "physicalResponsesInWindow": wire_ends,
                    "physicalDispatchesPerSecond": round(wire_starts / seconds, 3),
                    "physicalResponsesPerSecond": round(wire_ends / seconds, 3),
                    "latencyForPhysicalDispatchesInWindowMs": ns_to_ms(dispatch_window_latency)})
    stage = {
        "scheduledUsers": population, "attempt": attempt, "eligible": eligible,
        "nominalFullySustained": eligible and sustained == population,
        "integrityOk": not issues, "integrityIssues": issues,
        "distinctCookieFingerprints": len(fingerprints), "sessionsWithInHoldFill": fill_in_hold,
        "sessionsWithRequiredCompleteCycles": eligible_orders, "minimumCompleteInHoldCycles": min_cycles,
        "qualifiedTradingSessions": qualifying, "sustainedSameSessions": sustained,
        "observedActiveFloor": floor, "observedActivePeak": peak, "peakHttpInflight": peak_http,
        "secondsAtScheduledPopulation": durations[population] / NS,
        "secondsAtObservedPeak": durations[peak] / NS,
        "longestWindowAtObservedPeak": longest_peak,
        "overlapSecondsByActivePopulation": {str(n): t / NS for n, t in sorted(durations.items())},
        "holdStartNs": start, "holdEndNs": end, "commonHoldSeconds": (end - start) / NS,
        "periodSeconds": period / NS, "maximumActivityGapSeconds": 2 * period / NS,
        "connections": meta["connections"], "scheduledDispatchesAfterDeadline": late_dispatches,
        "missingRequestRows": missing, "hold": summary,
        "allSlots": {"scheduled": all_slots.scheduled, "attempted": all_slots.attempted,
                     "validated": all_slots.ok, "failedSlots": all_slots.scheduled - all_slots.ok,
                     "errorPctOfScheduled": ratio(all_slots.scheduled - all_slots.ok, all_slots.scheduled),
                     "attemptLatencyMs": ns_to_ms(all_slots.wire_latency)},
        "audit": audit, "fileSha256": file_hashes,
        "databaseAuditSha256": sha256(audit_file),
    }
    return stage


def headline(stage):
    if stage is None:
        return None
    return {
        "scheduledUsers": stage["scheduledUsers"], "attempt": stage["attempt"],
        "sustainedSameSessions": stage["sustainedSameSessions"],
        "observedActiveFloor": stage["observedActiveFloor"], "observedActivePeak": stage["observedActivePeak"],
        "errorPctOfScheduled": stage["hold"]["errorPctOfScheduled"],
        "p95DispatchMs": stage["hold"]["attemptLatencyMs"]["p95"],
        "p95FromDueMs": stage["hold"]["scheduledToResponseMs"]["p95"],
        "peakHttpInflight": stage["peakHttpInflight"],
        "holdSeconds": stage["commonHoldSeconds"],
    }


def report(run_id, stages):
    require(re.fullmatch(r"[A-Za-z0-9_-]{1,100}", run_id), "invalid run ID")
    require(stages, "no candidate supplied")
    data = [read_stage(Path(directory), Path(audit), run_id) for directory, audit in stages]
    identities = {(row["scheduledUsers"], row["attempt"]) for row in data}
    require(len(identities) == len(data), "candidate and attempt supplied twice")
    eligible = [row for row in data if row["eligible"]]
    fullest = max(eligible, key=lambda v: (v["scheduledUsers"], v["sustainedSameSessions"]), default=None)
    largest = max(eligible, key=lambda v: (v["sustainedSameSessions"], v["scheduledUsers"]), default=None)
    return {
        "schema": "lineholt.peak-report.v1", "runId": run_id,
        "highestEligibleTarget": headline(fullest), "largestSustainedCohort": headline(largest),
        "method": {
            "schedule": "Each visitor has a deterministic stagger. Count every due slot inside the common hold, including unsent slots and application validation failures.",
            "qualification": "Require a distinct session cookie, a validated one-share fill wholly inside the hold, and at least max(1, hold-cycle count minus one) complete four-action cycles with all requests inside the hold.",
            "activity": "Between two successful application completions at most two configured periods apart; half-open intervals clipped to the common hold. Sustained same sessions counts only the same visitors spanning that entire hold.",
            "timing": "Exact nearest-rank HTTP latency from dispatch to full response; separately from the scheduled due time to response. Both include failed attempts with a response end timestamp. Unsent slots enter the error denominator and have no latency sample.",
            "eligibility": "Validated audit, evidence integrity, positive sustained cohort, and strictly less than one percent failed scheduled hold slots. Measured concurrency may be smaller than the scheduled population.",
            "peakHttpInflight": "Sweep all physical request intervals intersecting the hold; at equal timestamps endings precede arrivals.",
        },
        "stages": data,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--stage", nargs=2, metavar=("STAGE_DIR", "AUDIT_JSON"), action="append", required=True)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    try:
        destination = args.output.resolve()
        for directory, audit in args.stage:
            sources = [Path(audit)] + [Path(directory) / name for name in ("step.json", "requests.csv.gz", "sessions.csv.gz")]
            require(all(p.resolve() != destination for p in sources), "output would overwrite source evidence")
        result = report(args.run_id, args.stage)
        with tempfile.NamedTemporaryFile("w", dir=destination.parent, delete=False, encoding="utf-8") as out:
            temporary = Path(out.name)
            try:
                json.dump(result, out, indent=2, ensure_ascii=False)
                out.write("\n")
                out.close()
                temporary.replace(destination)
            finally:
                temporary.unlink(missing_ok=True)
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.exit(2, f"Could not merge peak evidence: {error}\n")
    print(json.dumps({"highestEligibleTarget": result["highestEligibleTarget"],
                      "largestSustainedCohort": result["largestSustainedCohort"]}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
