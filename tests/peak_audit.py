"""Reconcile a paced Mesa paper-trading attempt against a single read-only SQLite snapshot."""
import argparse
from collections import Counter
import csv
from functools import lru_cache
import gzip
import hashlib
import json
from pathlib import Path
import re
import sqlite3


START = 1_000_000
NANO = 1_000_000_000
ZERO = {'yes': 0, 'no': 0}
BIDS = [(40, 120), (39, 160), (38, 210), (37, 300), (36, 440)]
ASKS = [(42, 80), (43, 140), (44, 190), (45, 280), (46, 360)]
ACTIONS = {'order', 'cancel', 'fill'}
NUMBER = r'(0|[1-9][0-9]*)'
STAGE_ID = re.compile(r'pk-([a-zA-Z0-9_-]+)-' + '-'.join([NUMBER] * 4) + r'-(order|cancel|fill)\Z')
REPAIR_ID = re.compile(r'pk-([a-zA-Z0-9_-]+)-' + '-'.join([NUMBER] * 3) + '-repair-' + NUMBER + r'\Z')


def fingerprint(payload):
    return hashlib.sha256(json.dumps(['mesa', payload], separators=(',', ':')).encode()).digest()


def order_digest(price, quantity):
    return fingerprint({'type': 'order', 'side': 'buy', 'outcome': 'yes', 'price': price, 'quantity': quantity})


@lru_cache(maxsize=1024)
def cancel_digest(order_id):
    return fingerprint({'type': 'cancel', 'orderId': order_id})


def book_after(fills):
    asks = [(price, size - (fills if price == 42 else 0)) for price, size in ASKS]
    def levels(rows, mirror=False):
        return [{'price': 100 - p if mirror else p, 'quantity': n} for p, n in rows if n > 0]
    return {'yes': {'bids': levels(BIDS), 'asks': levels(asks)},
            'no': {'bids': levels(asks, True), 'asks': levels(BIDS, True)}}


def rows(path):
    opener = gzip.open if path.suffix == '.gz' else open
    with opener(path, 'rt', encoding='utf-8', newline='') as contents:
        yield from csv.DictReader(contents)


def truth(value):
    if value in ('1', 'true', 'True'):
        return True
    if value in ('0', 'false', 'False'):
        return False
    raise ValueError('unrecognized raw-request validation flag')


class Audit:
    def __init__(self, db, args):
        self.db, self.args = db, args
        self.stage = (args.run_id, args.users, args.attempt)
        self.failures = Counter()
        self.checks = set()
        self.totals = Counter()
        self.owner_by_uid = {}
        self.uid_by_owner = {}
        self.clients = {}
        self.stage_receipts = {}
        self.credit = Counter()
        self.stock = Counter()
        self.stage_open = 0
        summary_bytes = args.summary.read_bytes() if args.summary else b''
        self.summary_sha = hashlib.sha256(summary_bytes).hexdigest() if summary_bytes else None
        self.summary = json.loads(summary_bytes) if summary_bytes else {}
        if self.summary:
            self.check('summary identifies this attempt',
                       (self.summary['run_id'], self.summary['users'], self.summary['attempt']) == self.stage)
        if args.sessions:
            for row in rows(args.sessions):
                uid = int(row['uid'])
                key = bytes.fromhex(row['cookie_sha256'])
                self.check('one valid identity per scheduled UID', uid not in self.clients and
                           len(key) == 32 and 0 <= uid < args.users)
                self.clients[uid] = key
            self.check('schedule contains all target sessions once',
                       len(self.clients) == len(set(self.clients.values())) == args.users)

    def check(self, name, condition):
        self.checks.add(name)
        if not condition:
            self.failures[name] += 1
        return bool(condition)

    def session(self, owner, state, receipts):
        """All accepted intents, including earlier attempts, must explain the current private state."""
        pending = {}
        cancellations = {}
        repaired = {}
        fills_at = Counter()
        counts_by_time = Counter()
        for request_id, digest, at in receipts:
            match = STAGE_ID.fullmatch(request_id)
            repair = REPAIR_ID.fullmatch(request_id)
            if not self.check('all private commands belong to the isolated workload', match or repair):
                continue
            parsed = match or repair
            run, users, attempt, uid = parsed[1], int(parsed[2]), int(parsed[3]), int(parsed[4])
            stage = run, users, attempt
            # Later attempts can reuse consistent UIDs. Independent runs can reuse the same UID range.
            user_key = (run, uid)
            self.check('UIDs identify distinct stable sessions within each run',
                       0 <= uid < users and self.owner_by_uid.setdefault(user_key, owner) == owner and
                       self.uid_by_owner.setdefault((run, owner), uid) == uid)
            counts_by_time[at] += 1
            if stage == self.stage and self.args.sessions:
                self.check('committed writer matches the scheduled session', owner == self.clients.get(uid))
            if repair:
                order_id = int(parsed[5])
                self.check('recovery uses a distinct committed cancellation of the named ticket',
                           digest == cancel_digest(order_id) and order_id not in repaired)
                repaired[order_id] = at
                if stage == self.stage:
                    self.totals['stageRepairs'] += 1
                continue
            cycle, op = int(match[5]), match[6]
            slot = stage, cycle
            if op == 'order':
                self.check('resting buy is exactly three Yes shares at one cent',
                           digest == REST_DIGEST and slot not in pending)
                pending[slot] = at
            elif op == 'cancel':
                self.check('each cycle has at most one cancellation', slot not in cancellations)
                cancellations[slot] = (digest, at)
            else:
                self.check('one scheduled fill intent per session and attempt at 42 cents',
                           cycle == 2 and digest == FILL_DIGEST)
                fills_at[at] += 1
            if stage == self.stage:
                key = uid, cycle, op
                self.check('each stage mutation is committed once', key not in self.stage_receipts)
                self.stage_receipts[key] = at
        # The engine allocates ticket IDs from state.version + 1. Actions timestamped in
        # the same whole second can be checked against that second's range of version IDs.
        ids_by_time = {}
        next_id = 2
        for at, count in sorted(counts_by_time.items()):
            ids_by_time[at] = range(next_id, next_id + count)
            next_id += count
        self.check('private state version equals all unique durable actions', state['version'] == next_id - 1)
        by_digest = {cancel_digest(i): i for i in range(2, next_id)}
        used_ids = set()
        orphan_slots = []
        for slot, at in pending.items():
            if slot not in cancellations:
                orphan_slots.append((slot, at))
                continue
            digest, cancelled_at = cancellations[slot]
            order_id = by_digest.get(digest)
            self.check('normal cancellation is unique and binds its original resting ticket',
                       order_id in ids_by_time[at] and order_id not in used_ids and at <= cancelled_at)
            used_ids.add(order_id)
        self.check('all normal cancellations have a resting command', cancellations.keys() <= pending.keys())
        open_by_id = {}
        for ticket in state['orders']:
            order_id = ticket['id']
            self.check('live ticket has its original limit, size and side',
                       order_id not in open_by_id and ticket == {'id': order_id, 'side': 'buy',
                       'outcome': 'yes', 'price': 1, 'quantity': 3, 'remaining': 3})
            open_by_id[order_id] = ticket
        outstanding_or_repaired = set(open_by_id) | set(repaired)
        self.check('open, cancelled and recovered tickets are disjoint',
                   not (open_by_id.keys() & repaired.keys()) and not (used_ids & outstanding_or_repaired))
        for slot, at in orphan_slots:
            candidates = outstanding_or_repaired & set(ids_by_time[at])
            if self.check('every unmatched order remains open or has one recovery', bool(candidates)):
                order_id = min(candidates)
                outstanding_or_repaired.remove(order_id)
                self.check('a recovery follows its accepted order', repaired.get(order_id, at) >= at)
                if slot[0] == self.stage and order_id in open_by_id:
                    self.stage_open += 1
        self.check('no unexplained open or recovered orders', not outstanding_or_repaired)
        self.reconcile_balance(state, fills_at, len(open_by_id))

    def reconcile_balance(self, state, fills_at, open_count):
        market, account = state['market'], state['account']
        fills = sum(fills_at.values())
        self.check('seed executions do not exceed original top-level inventory', fills <= ASKS[0][1])
        chart = Counter((p['at'], p['price'], p['quantity']) for p in market['chart'])
        self.check('each fill receipt has its own 42-cent print and no unrelated execution',
                   chart == Counter({(at, 42, 1): count for at, count in fills_at.items()}))
        self.check('persisted seed depth and mirrored No book match all fills',
                   market['status'] == 'open' and market['result'] is None and
                   market['lastPrice'] == (42 if fills else 41) and market['book'] == book_after(fills))
        self.check('visitor share stock and reserved positions reconcile',
                   account['positions'] == {'yes': fills, 'no': 0} and account['reservedPositions'] == ZERO)
        reserved = 3 * open_count
        self.check('visitor cash and actual resting reservations reconcile',
                   account['reserved'] == reserved and account['available'] == START - 42 * fills - reserved)
        # Mesa's synthetic counterparty has a published inventory ladder. It does
        # not persist a separate cash wallet. Reconstruct its proceeds from prints.
        self.credit.update(openingCents=START, availableCents=account['available'], reservedCents=account['reserved'],
                           inferredSeedProceedsCents=sum(price * qty * n for (_, price, qty), n in chart.items()))
        self.stock.update(originalSeedAskShares=sum(q for _, q in ASKS),
                          remainingSeedAskShares=sum(l['quantity'] for l in market['book']['yes']['asks']),
                          visitorYesShares=account['positions']['yes'])
        self.totals.update(databaseSessions=1, allStageOpenOrders=open_count, allStageSeedFills=fills)

    def storage(self):
        # Both SQLite tables are keyed by the private session hash. Stream their primary
        # key order so even a pristine pre-enrolled session is reconciled exactly once.
        cursor = iter(self.db.execute('SELECT session_id,request_id,digest,at FROM actions ORDER BY session_id, request_id'))
        action = next(cursor, None)
        for owner, raw in self.db.execute('SELECT id,state FROM sessions ORDER BY id'):
            present = []
            while action is not None and action[0] <= owner:
                if self.check('receipt belongs to a persisted session', action[0] == owner):
                    present.append(action[1:])
                action = next(cursor, None)
            if self.args.sessions:
                self.scheduled_found.discard(owner)
            self.session(owner, json.loads(raw), present)
        self.check('no orphan command or scheduled identity', action is None and not self.scheduled_found)
        for table in ('featured_accounts', 'community_requests', 'community_wallets', 'community_portfolios'):
            count, = self.db.execute('SELECT count(*) FROM ' + table).fetchone()
            self.check('workload did not trade or add funding in other desks', count == 0)
        for (raw,) in self.db.execute('SELECT body FROM community_rooms'):
            self.check('isolated workload has only autonomous shared rooms', json.loads(raw).get('practice') is not None)

    def client_comparison(self):
        if not self.args.requests:
            return None
        returned = set()
        nonconfirmed = set()
        skipped = set()
        unambiguous_rejections = set()
        for row in rows(self.args.requests):
            if row['op'] not in ACTIONS:
                continue
            key = int(row['uid']), int(row['cycle']), row['op']
            self.check('scheduled telemetry has one row per mutation',
                       key not in returned and key not in nonconfirmed and key not in skipped and
                       0 <= key[0] < self.args.users)
            success = truth(row['ok'])
            if not row['start_ns']:
                self.check('unissued slots have no HTTP response', not success and not row['end_ns'] and
                           row['status'] == '0' and row['error'] in ('dependency_skip', 'scheduler_drop'))
                skipped.add(key)
            elif success:
                self.check('client validated an HTTP success', 200 <= int(row['status']) < 300)
                returned.add(key)
            else:
                nonconfirmed.add(key)
                if row['status'].isdigit() and 400 <= int(row['status']) < 500:
                    unambiguous_rejections.add(key)
        durable = set(self.stage_receipts)
        self.check('every client-confirmed mutation is durable', returned <= durable)
        self.check('every durable mutation has a raw physical attempt', durable <= (returned | nonconfirmed))
        self.check('definitive HTTP rejections produced no mutations', not durable & unambiguous_rejections)
        return {'confirmed': len(returned), 'durable': len(durable), 'durableWithoutConfirmation': len(durable-returned),
                'confirmedMissingFromDatabase': len(returned-durable), 'failedOrUnconfirmed': len(nonconfirmed),
                'physicalAttempts': len(returned) + len(nonconfirmed), 'unsentScheduledSlots': len(skipped)}

    def measured_activity(self):
        if not self.summary:
            return None
        start, end = self.summary['hold_start_ns'], self.summary['hold_end_ns']
        self.check('common hold is nonempty', end > start)
        writers, possible, fills, possible_fills = set(), set(), set(), set()
        buckets = [set() for _ in range(max(0,(end-start + 5*NANO-1)//(5*NANO)))]
        for (uid, _, op), at in self.stage_receipts.items():
            lo, hi = at*NANO, (at+1)*NANO
            if lo < end and hi > start:
                possible.add(uid)
                if op == 'fill':
                    possible_fills.add(uid)
            if start <= lo and hi <= end:
                writers.add(uid)
                if op == 'fill':
                    fills.add(uid)
                index = (lo-start)//(5*NANO)
                if hi <= min(end,start+(index+1)*5*NANO):
                    buckets[index].add(uid)
        return {'holdStartNs': start, 'holdEndNs': end, 'windowWriters': len(writers),
                'possibleWindowWriters': len(possible), 'windowFillSessions': len(fills),
                'possibleWindowFillSessions': len(possible_fills), 'bucketSeconds': 5,
                'writersEachMeasuredBucket': [len(group) for group in buckets],
                'timestampResolutionSeconds': 1}

    def report(self):
        self.scheduled_found = set(self.clients.values())
        self.storage()
        comparison = self.client_comparison()
        counts = Counter(op for _, _, op in self.stage_receipts)
        writers = {uid for uid, _, _ in self.stage_receipts}
        fill_users = {uid for uid, _, op in self.stage_receipts if op == 'fill'}
        total = self.summary.get('total_cycles')
        expected = None
        complete = None
        if total is not None:
            self.check('cycle indexes lie in scheduled range',
                       total >= 3 and all(0 <= cycle < total for _, cycle, _ in self.stage_receipts))
            expected = {'orders': self.args.users*total, 'cancellations': self.args.users*total,
                        'seedFills': self.args.users}
            complete = sum(all((uid, cycle, op) in self.stage_receipts for cycle in range(total)
                               for op in ('order','cancel')) and uid in fill_users for uid in range(self.args.users))
        activity = self.measured_activity()
        final = sum(self.credit[k] for k in ('availableCents','reservedCents','inferredSeedProceedsCents'))
        delta = final - self.credit['openingCents']
        self.check('visitor cash plus inferred seed proceeds equals opening allocation', delta == 0)
        self.check('seed ask stock plus visitor Yes stock equals opening ask inventory',
                   self.stock['remainingSeedAskShares'] + self.stock['visitorYesShares'] == self.stock['originalSeedAskShares'])
        return {'schema':'lineholt.peak-audit.v1', 'runId':self.args.run_id, 'users':self.args.users,
                'attempt':self.args.attempt, 'ok':not self.failures, 'uniqueSessions':self.totals['databaseSessions'],
                'stepSha256':self.summary_sha,
                'activeTraderSessions':len(writers), 'fillSessions':len(fill_users), 'commands':{
                    'orders':counts['order'], 'cancellations':counts['cancel'], 'seedFills':counts['fill'],
                    'outstandingOrders':self.stage_open, 'recoveryCancellations':self.totals['stageRepairs']},
                'expectedCommands':expected, 'completeMutationSessions':complete,
                'stageMutationsComplete':None if complete is None else complete == self.args.users,
                'allAttemptOpenOrders':self.totals['allStageOpenOrders'], 'allAttemptSeedFills':self.totals['allStageSeedFills'],
                'activity':activity, 'clientComparison':comparison, 'verifiedSessionManifest':bool(self.args.sessions),
                'creditConservation':{'initialCents':self.credit['openingCents'], 'finalCents':final,
                                      'deltaCents':delta, **self.credit}, 'shareConservation':dict(self.stock),
                'checks':{k: k not in self.failures for k in sorted(self.checks)}, 'failureCounts':dict(self.failures)}


REST_DIGEST = order_digest(1, 3)
FILL_DIGEST = order_digest(42, 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--database', required=True, type=Path)
    parser.add_argument('--run-id', required=True)
    parser.add_argument('--users', required=True, type=int)
    parser.add_argument('--attempt', type=int, default=1)
    parser.add_argument('--summary', type=Path, help='optional stage step.json for planned cycles and common hold')
    parser.add_argument('--sessions', type=Path, help='optional stage sessions.csv.gz for exact scheduled membership')
    parser.add_argument('--requests', type=Path, help='optional stage requests.csv.gz for physical attempt comparison')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if args.users < 1 or args.attempt < 1:
        parser.error('users and attempt must be positive')
    uri = args.database.resolve().as_uri() + '?mode=ro'
    with sqlite3.connect(uri, uri=True, timeout=20) as db:
        db.execute('PRAGMA query_only=ON')
        db.execute('BEGIN')
        result = Audit(db, args).report()
    args.output.write_text(json.dumps(result, indent=2, sort_keys=True) + '\n', encoding='utf-8')
    return 0 if result['ok'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
