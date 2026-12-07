#!/usr/bin/env python3
"""Run regularly active paper traders against a guarded, disposable Lineholt instance.

Enroll first, then run each population into its own fresh output directory. Enrollment
and recovery never contribute to timed figures. Requests use a fixed local tunnel,
a hard connection ceiling and no transport retries. The private enrollment database
contains live cookies and must stay on the generator. Only aggregate results belong
in public reports.
"""

import argparse
import asyncio
from collections import Counter
import contextlib
import csv
from dataclasses import dataclass
import fcntl
import gzip
import hashlib
from http.cookies import SimpleCookie
import ipaddress
import json
import math
import os
from pathlib import Path
import re
import signal
import sqlite3
import stat
import sys
import time

from load100k_client import APP_PORT, ORIGIN, START, guard


NS = 1_000_000_000
MS = 1_000_000
HOST = str(ipaddress.IPv4Address(0x7f000001))
OPS = ('book', 'order', 'cancel', 'portfolio')
LIMIT = 256 * 1024
READ = '/api/state'
WRITE = '/api/action'
REQUEST_FIELDS = ('uid', 'cycle', 'op', 'due_ns', 'start_ns', 'end_ns', 'status', 'ok', 'error')
SESSION_FIELDS = ('uid', 'cookie_sha256', 'planned', 'attempted', 'validated', 'complete_cycles',
                  'hold_cycles', 'hold_validated', 'first_ok_ns', 'last_ok_ns', 'max_gap_ns', 'covered')


def check(condition, message):
    if not condition:
        raise ValueError(message)


def digest(cookie):
    return hashlib.sha256(cookie.encode('ascii')).hexdigest()


def secure_dir(path, fresh=False):
    path.mkdir(parents=True, exist_ok=not fresh, mode=0o700)
    st = path.lstat()
    check(stat.S_ISDIR(st.st_mode) and st.st_uid == os.geteuid() and not st.st_mode & 0o077,
          'Private directory must be owned by this account, mode 0700')


def store(path, run):
    secure_dir(path)
    filename = path / 'sessions.sqlite3'
    fd = os.open(filename, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    st = os.fstat(fd)
    os.close(fd)
    check(stat.S_ISREG(st.st_mode) and st.st_uid == os.geteuid() and not st.st_mode & 0o077,
          'Session store must be a private regular file')
    db = sqlite3.connect(filename)
    db.executescript("""
        CREATE TABLE IF NOT EXISTS identity(run TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS visitor(uid INTEGER PRIMARY KEY,cookie TEXT UNIQUE NOT NULL);
        CREATE TABLE IF NOT EXISTS stage(users INTEGER,attempt INTEGER,state TEXT NOT NULL,
                                         PRIMARY KEY(users,attempt));
    """)
    known = db.execute('SELECT run FROM identity').fetchall()
    check(not known or known == [(run,)], 'Enrollment belongs to another run')
    with db:
        db.execute('INSERT OR IGNORE INTO identity VALUES(?)', (run,))
    return db


class Pool:
    """Single-loop HTTP/1.1 pool. Connections are reusable only after a complete body."""

    def __init__(self, limit):
        self.slots = asyncio.Semaphore(limit)
        self.idle = []
        self.inflight = self.peak = 0

    async def exchange(self, path, body=None, cookie=''):
        check(path in (READ, WRITE, '/api/session'), 'Unexpected app route')
        reader = writer = None
        self.inflight += 1
        self.peak = max(self.peak, self.inflight)
        try:
            if self.idle:
                reader, writer = self.idle.pop()
            else:
                reader, writer = await asyncio.open_connection(HOST, APP_PORT, limit=16_384)
            data = b'' if body is None else json.dumps(body, separators=(',', ':')).encode()
            verb = 'GET' if body is None else 'POST'
            head = [f'{verb} {path} HTTP/1.1', f'Host: localhost:{APP_PORT}', f'Origin: {ORIGIN}',
                    'Connection: keep-alive', 'Accept: application/json']
            if body is not None:
                head += ['Content-Type: application/json', f'Content-Length: {len(data)}']
            if cookie:
                head.append('Cookie: lineholt_session=' + cookie)
            writer.write(('\r\n'.join(head) + '\r\n\r\n').encode('ascii') + data)
            await writer.drain()
            raw = await reader.readuntil(b'\r\n\r\n')
            lines = raw.decode('iso-8859-1').split('\r\n')
            status = int(lines[0].split()[1])
            headers = {name.lower(): value.strip() for name, value in
                       (line.split(':', 1) for line in lines[1:] if line)}
            size = int(headers['content-length'])
            check(0 <= size <= LIMIT and 'transfer-encoding' not in headers, 'Unexpected response framing')
            payload = await reader.readexactly(size)
            if headers.get('connection', '').lower() != 'close' and not reader.at_eof():
                self.idle.append((reader, writer))
                writer = None
            return status, headers, payload
        finally:
            self.inflight -= 1
            if writer:
                writer.close()

    async def setup_request(self, path, body=None, cookie=''):
        async with self.slots:
            status, headers, payload = await asyncio.wait_for(self.exchange(path, body, cookie), 10)
        check(status == 200, f'Untimed request returned HTTP {status}')
        return json.loads(payload), headers

    def close(self):
        for _, writer in self.idle:
            writer.close()
        self.idle.clear()


def account(data, held=False, shares=None):
    a = data['account']
    yes = a['positions']['yes']
    check(type(yes) is int and 0 <= yes < 80 and (shares is None or yes == shares), 'position')
    expected_reserved = 3 if held else 0
    check(a['available'] == START - 42 * yes - expected_reserved and a['reserved'] == expected_reserved,
          'cash_or_reserve')
    check(a['positions']['no'] == 0 and a['reservedPositions'] == {'yes': 0, 'no': 0}, 'other_shares')
    m = data['market']
    check(m['status'] == 'open' and m['book']['yes']['bids'][0] == {'price': 40, 'quantity': 120}
          and m['book']['yes']['asks'][0] == {'price': 42, 'quantity': 80 - yes}, 'seed_depth')
    check(len(m['chart']) == yes and (not yes or (m['chart'][-1]['price'], m['chart'][-1]['quantity']) == (42, 1)),
          'trade_tape')
    orders = data['orders']
    if held:
        check(len(orders) == 1 and (orders[0]['side'], orders[0]['outcome'], orders[0]['price'],
              orders[0]['quantity'], orders[0]['remaining']) == ('buy', 'yes', 1, 3, 3), 'rested_order')
    else:
        check(not orders, 'open_orders')
    return yes


async def enroll(args, db, pool, key):
    seen = db.execute('SELECT count(*) FROM visitor').fetchone()[0]
    all_ids = db.execute('SELECT uid FROM visitor ORDER BY uid').fetchall()
    check(all(0 <= uid < 10000 for uid, in all_ids), 'Invalid enrollment index')
    if seen:
        cookie = db.execute('SELECT cookie FROM visitor ORDER BY uid LIMIT 1').fetchone()[0]
        await asyncio.to_thread(guard, args.run_id, key, digest(cookie))
        await pool.setup_request(READ, cookie=cookie)
    existing = {uid for uid, in all_ids}
    missing = [i for i in range(args.users) if i not in existing]

    async def one(uid):
        data, headers = await pool.setup_request('/api/session', {})
        account(data, shares=0)
        cookies = SimpleCookie()
        cookies.load(headers['set-cookie'])
        item = cookies.get('lineholt_session')
        check(item and re.fullmatch('[a-f0-9]{64}', item.value) and item['httponly'] and item['path'] == '/',
              'Malformed fresh cookie')
        return uid, item.value

    if missing:
        uid, cookie = await one(missing[0])
        await asyncio.to_thread(guard, args.run_id, key, digest(cookie))
        with db:
            db.execute('INSERT INTO visitor VALUES(?,?)', (uid, cookie))
        missing = missing[1:]
    start = asyncio.get_running_loop().time()
    for n in range(0, len(missing), 8):
        batch = missing[n:n + 8]
        async def admit(i, uid):
            await asyncio.sleep(max(0, start + (n+i+1)/args.rate - asyncio.get_running_loop().time()))
            return await one(uid)
        results = await asyncio.gather(*(admit(i, uid) for i, uid in enumerate(batch)), return_exceptions=True)
        with db:
            for result in results:
                if not isinstance(result, BaseException):
                    db.execute('INSERT INTO visitor VALUES(?,?)', result)
        for result in results:
            if isinstance(result, BaseException):
                raise result
        # A slow batch must not cause a subsequent catch-up burst.
        start = max(start, asyncio.get_running_loop().time() - (n + len(batch))/args.rate)
        if (n + len(batch)) // 1000 > n // 1000:
            print(json.dumps({'enrollment_saved': seen + 1 + n + len(batch)}), flush=True)
    print(json.dumps({'run_id': args.run_id, 'enrolled': db.execute('SELECT count(*) FROM visitor').fetchone()[0]}))


def csv_gz(path, fields, files):
    stream = gzip.open(path, 'xt', encoding='ascii', newline='', compresslevel=1)
    files.enter_context(stream)
    writer = csv.writer(stream)
    writer.writerow(fields)
    return writer


def write_json(path, result):
    with path.open('x', encoding='utf-8') as stream:
        json.dump(result, stream, indent=2, sort_keys=True)
        stream.write('\n')


def quantile(counts, fraction):
    size = sum(counts.values())
    target = math.ceil(size * fraction)
    cumulative = 0
    for value in sorted(counts):
        cumulative += counts[value]
        if cumulative >= target:
            return value
    return None


def coverage(times, lo, hi, gap):
    """Contiguous validated neighbor pairs, clipped to the common hold."""
    found = []
    for a, b in zip(times, times[1:]):
        if b - a > gap or b <= lo or a >= hi:
            continue
        left, right = max(lo, a), min(hi, b)
        if found and found[-1][1] == left:
            found[-1] = (found[-1][0], right)
        elif left < right:
            found.append((left, right))
    return found


def sweep(events, lo, hi, configured):
    current = peak = full_ns = 0
    floor = configured
    previous = lo
    for now, change in sorted(events.items()):
        if now > previous:
            peak, floor = max(current, peak), min(current, floor)
            if current == configured:
                full_ns += now - previous
        current += change
        previous = now
    if previous < hi:
        peak, floor = max(current, peak), min(current, floor)
        if current == configured:
            full_ns += hi - previous
    return floor, peak, full_ns


@dataclass
class Visitor:
    uid: int
    cookie: str
    shares: int | None = None
    version: int | None = None
    order_id: int | None = None

    def command(self, prefix, cycle, op):
        if op in ('book', 'portfolio'):
            return READ, None
        req = {'requestId': f'{prefix}-{self.uid}-{cycle}-{op}', 'expectedVersion': self.version}
        if op == 'cancel':
            req.update(type='cancel', orderId=self.order_id)
        else:
            req.update(type='order', side='buy', outcome='yes', quantity=1 if op=='fill' else 3,
                       price=42 if op=='fill' else 1)
        return WRITE, req

    def validate(self, data, op):
        v = data['version']
        write = op in ('order', 'cancel', 'fill')
        check(type(v) is int and (self.version is None or v == self.version + int(write)), 'version')
        shares = self.shares
        if op == 'fill':
            shares += 1
        self.shares = account(data, held=op=='order', shares=shares)
        self.order_id = data['orders'][0]['id'] if op=='order' else None
        self.version = v


class Stage:
    def __init__(self, args, pool, files):
        self.a, self.pool = args, pool
        self.wall = time.time_ns()
        self.mono = time.monotonic_ns()
        self.origin = self.wall + NS
        self.p = args.period * NS
        self.hold = args.hold * NS
        self.lo, self.hi = self.origin + 8*self.p, self.origin + 8*self.p + self.hold
        self.cycles = self.hold // (4*self.p) + 3
        self.prefix = f'pk-{args.run_id}-{args.users}-{args.attempt}'
        self.requests = csv_gz(args.out/'requests.csv.gz', REQUEST_FIELDS, files)
        self.sessions = csv_gz(args.out/'sessions.csv.gz', SESSION_FIELDS, files)
        self.ops = Counter()
        self.errors = Counter()
        self.http = Counter()
        self.delay = Counter()
        self.latency = Counter()
        self.hold_latency = Counter()
        self.metrics = Counter()
        self.active = Counter()
        self.http_events = Counter()
        self.interrupted = False
        self.outstanding = self.max_outstanding = 0

    def now(self):
        return self.wall + time.monotonic_ns() - self.mono

    async def at(self, due):
        delay = (due - self.now()) / NS
        if delay > 0:
            await asyncio.sleep(delay)

    async def slot(self, trader, cycle, op, due):
        """Wait for a real HTTP slot, then send once. Completed means body received."""
        await self.at(due)
        if self.interrupted:
            return None, None, 0, 'interrupted'
        remaining = (due + self.p - self.now()) / NS
        if remaining <= 0:
            return None, None, 0, 'scheduler_drop'
        try:
            await asyncio.wait_for(self.pool.slots.acquire(), remaining)
        except asyncio.TimeoutError:
            return None, None, 0, 'scheduler_drop'
        issued = False
        try:
            start = self.now()
            if self.interrupted:
                return None, None, 0, 'interrupted'
            if start >= due+self.p:
                return None, None, 0, 'scheduler_drop'
            path, body = trader.command(self.prefix, cycle, op)
            self.outstanding += 1
            self.max_outstanding = max(self.max_outstanding, self.outstanding)
            issued = True
            status = 0
            try:
                status, _, raw = await asyncio.wait_for(self.pool.exchange(path, body, trader.cookie), 10)
                end = self.now()
            except asyncio.TimeoutError:
                return start, self.now(), status, 'timeout'
            except (OSError, EOFError, asyncio.IncompleteReadError, asyncio.LimitOverrunError, ValueError,
                    KeyError, IndexError):
                return start, self.now(), status, 'transport'
            if status != 200:
                return start, end, status, 'http'
            try:
                trader.validate(json.loads(raw), op)
            except (ValueError, KeyError, IndexError, TypeError) as error:
                label = str(error)
                if not re.fullmatch('[a-z_]{2,26}', label):
                    label = 'schema'
                return start, end, status, 'semantic_' + label
            return start, end, status, ''
        finally:
            if issued:
                self.outstanding -= 1
            self.pool.slots.release()

    async def user(self, uid, cookie):
        trader = Visitor(uid, cookie)
        times = []
        attempted = complete = hold_cycles = hold_ok = 0
        failed = False
        shift = uid * (4*self.p) // self.a.users
        for cycle in range(self.cycles):
            good = contained = 0
            for index, base in enumerate(OPS):
                op = 'fill' if cycle == 2 and index == 0 else base
                due = self.origin + shift + (4*cycle + index)*self.p
                if failed:
                    start, end, status, err = None, None, 0, 'dependency_skip'
                else:
                    start, end, status, err = await self.slot(trader, cycle, op, due)
                ok = not err
                self.requests.writerow((uid, cycle, op, due, start, end, status, int(ok), err))
                self.ops[op] += 1
                due_in_hold = self.lo <= due < self.hi
                if due_in_hold:
                    self.metrics['hold_planned'] += 1
                if start is not None:
                    attempted += 1
                    self.metrics['attempted'] += 1
                    self.http[status] += 1
                    self.delay[(start - due + MS-1)//MS] += 1
                    ms = (end-start + MS-1)//MS
                    self.latency[ms] += 1
                    left, right = max(start, self.lo), min(end, self.hi)
                    if left < right:
                        self.http_events[left] += 1
                        self.http_events[right] -= 1
                    if self.lo <= start < self.hi:
                        self.hold_latency[ms] += 1
                if err:
                    self.errors[err] += 1
                    if due_in_hold:
                        self.metrics['hold_failed_slots'] += 1
                    failed = True
                    continue
                times.append(end)
                good += 1
                self.metrics['validated'] += 1
                if due_in_hold:
                    self.metrics['hold_validated_slots'] += 1
                if self.lo <= start and end < self.hi:
                    contained += 1
                    hold_ok += 1
                    if op == 'fill':
                        self.metrics['hold_verified_fills'] += 1
            complete += int(good == 4)
            hold_cycles += int(contained == 4)
        intervals = coverage(times, self.lo, self.hi, 2*self.p)
        covered = intervals == [(self.lo, self.hi)]
        for start, end in intervals:
            self.active[start] += 1
            self.active[end] -= 1
        self.metrics['fully_covered_users'] += int(covered)
        self.metrics['users_all_cycles'] += int(complete == self.cycles)
        self.metrics['users_minimum_hold_cycles'] += int(hold_cycles >= self.cycles-4)
        self.sessions.writerow((uid, digest(cookie), 4*self.cycles, attempted, len(times), complete,
                                hold_cycles, hold_ok, times[0] if times else None, times[-1] if times else None,
                                max((b-a for a,b in zip(times,times[1:])), default=0), int(covered)))

    def report(self):
        users = self.a.users
        floor, peak, full = sweep(self.active, self.lo, self.hi, users)
        _, http_peak, _ = sweep(self.http_events, self.lo, self.hi, self.a.connections)
        passed = (not self.interrupted and not self.errors and self.metrics['users_all_cycles'] == users
                  and self.metrics['hold_verified_fills'] == users and self.metrics['users_minimum_hold_cycles'] == users
                  and self.metrics['fully_covered_users'] == users and floor == users and full == self.hold)
        return dict(schema=1, run_id=self.a.run_id, users=users, attempt=self.a.attempt,
                    stage_start_ns=self.origin, stage_end_ns=self.now(), period_ns=self.p, deadline_ns=self.p,
                    max_gap_ns=2*self.p, hold_ns=self.hold, hold_start_ns=self.lo, hold_end_ns=self.hi,
                    total_cycles=self.cycles, connections=self.a.connections, planned=users*self.cycles*4,
                    operations=self.ops, errors=self.errors, http_statuses=self.http,
                    latency_ms_ceiling=self.latency, hold_latency_ms_ceiling=self.hold_latency,
                    scheduler_delay_ms_ceiling=self.delay,
                    p95_request_ms_ceiling=quantile(self.latency,.95),
                    p95_hold_request_ms_ceiling=quantile(self.hold_latency,.95),
                    p95_scheduler_delay_ms_ceiling=quantile(self.delay,.95),
                    max_scheduler_delay_ms_ceiling=max(self.delay, default=None),
                    peak_requests=self.max_outstanding, hold_peak_requests=http_peak, hold_active_floor=floor,
                    hold_active_peak=peak, hold_at_configured_ns=full, metrics=self.metrics, passed=passed)

    async def progress(self):
        while True:
            await asyncio.sleep(15)
            print(json.dumps({'stage_users': self.a.users,'attempted': self.metrics['attempted'],
                              'validated': self.metrics['validated'], 'errors': sum(self.errors.values())}),
                  flush=True)


async def stage(args, db, pool, people):
    last = db.execute('SELECT users,attempt,state FROM stage ORDER BY rowid DESC LIMIT 1').fetchone()
    check(not last or last[2] in ('passed', 'recovered'), 'Run untimed recover for the last incomplete stage first')
    prior = db.execute('SELECT coalesce(max(attempt),0) FROM stage WHERE users=?', (args.users,)).fetchone()[0]
    check(args.attempt == prior+1, 'Use the next unused stage attempt number')
    secure_dir(args.out, fresh=True)
    with db:
        db.execute('INSERT INTO stage VALUES(?,?,?)', (args.users, args.attempt, 'started'))
    with contextlib.ExitStack() as files:
        run = Stage(args, pool, files)
        loop = asyncio.get_running_loop()
        for sig in (signal.SIGINT, signal.SIGTERM):
            loop.add_signal_handler(sig, setattr, run, 'interrupted', True)
        ticker = asyncio.create_task(run.progress())
        try:
            await asyncio.gather(*(run.user(uid, cookie) for uid, cookie in people))
        finally:
            for sig in (signal.SIGINT, signal.SIGTERM):
                loop.remove_signal_handler(sig)
            ticker.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await ticker
        result = run.report()
    write_json(args.out/'step.json', result)
    with db:
        db.execute('UPDATE stage SET state=? WHERE users=? AND attempt=?',
                   ('passed' if result['passed'] else 'failed', args.users, args.attempt))
    print(json.dumps({k: result[k] for k in ('users','attempt','passed','errors','peak_requests',
                     'hold_active_floor','hold_active_peak','p95_hold_request_ms_ceiling')}), flush=True)
    return result['passed']


async def recover(args, db, pool, people):
    last = db.execute('SELECT users,attempt,state FROM stage ORDER BY rowid DESC LIMIT 1').fetchone()
    check(last and last[:2] == (args.users, args.attempt) and last[2] in ('started','failed'),
          'Only the last incomplete attempt can be recovered')
    secure_dir(args.out, fresh=True)
    counts = Counter()
    async def inspect(uid, cookie):
        got = await pool.setup_request(READ, cookie=cookie)
        state = got[0]
        held = bool(state['orders'])
        shares = account(state, held=held)
        order_id = None
        if held:
            order_id = state['orders'][0]['id']
            body = {'type':'cancel','orderId':order_id,'expectedVersion':state['version'],
                    'requestId':f'pk-{args.run_id}-{args.users}-{args.attempt}-{uid}-repair-{order_id}'}
            cancelled, _ = await pool.setup_request(WRITE, body, cookie)
            account(cancelled, shares=shares)
            verified, _ = await pool.setup_request(READ, cookie=cookie)
            account(verified, shares=shares)
        return uid, order_id, shares
    with contextlib.ExitStack() as files:
        log = csv_gz(args.out/'recovery.csv.gz', ('uid','cancelled_order_id','shares','ok','error'), files)
        for n in range(0,len(people),8):
            batch = people[n:n+8]
            results = await asyncio.gather(*(inspect(*pair) for pair in batch), return_exceptions=True)
            for (uid,_), result in zip(batch,results):
                if isinstance(result, BaseException):
                    counts['failed'] += 1
                    log.writerow((uid,'','',0,type(result).__name__))
                else:
                    _, order, shares = result
                    counts['checked'] += 1
                    counts['cancelled'] += int(order is not None)
                    log.writerow((uid,order,shares,1,''))
    write_json(args.out/'recovery.json', dict(run_id=args.run_id,users=args.users,attempt=args.attempt,counts=counts))
    if not counts['failed']:
        with db:
            db.execute("UPDATE stage SET state='recovered' WHERE users=? AND attempt=?", (args.users,args.attempt))
    return not counts['failed']


async def execute(args):
    token = os.environ.get('LINEHOLT_LOAD_TOKEN','')
    check(re.fullmatch('[a-f0-9]{64}',token), 'Expected the private isolation token')
    key = bytes.fromhex(token)
    await asyncio.to_thread(guard, args.run_id, key)
    os.umask(0o077)
    with contextlib.closing(store(args.state, args.run_id)) as db:
        # Enrollment, recovery and overlapping populations share the same private visitors.
        lock_fd = os.open(args.state/'sessions.sqlite3', os.O_RDONLY | os.O_NOFOLLOW)
        pool = Pool(args.connections if args.command=='stage' else 8)
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if args.command == 'enroll':
                await enroll(args, db, pool, key)
                return True
            people = db.execute('SELECT uid,cookie FROM visitor WHERE uid<? ORDER BY uid', (args.users,)).fetchall()
            check([p[0] for p in people] == list(range(args.users)), 'Requested visitors must be enrolled first')
            await asyncio.to_thread(guard, args.run_id, key, digest(people[0][1]))
            await pool.setup_request(READ, cookie=people[0][1])
            pool.peak = 0
            if args.command == 'recover':
                return await recover(args, db, pool, people)
            return await stage(args, db, pool, people)
        finally:
            pool.close()
            os.close(lock_fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest='command', required=True)
    for mode in ('enroll','stage','recover'):
        cmd = modes.add_parser(mode)
        cmd.add_argument('--run-id', required=True)
        cmd.add_argument('--state', required=True, type=Path)
        cmd.add_argument('--users', required=True, type=int)
        if mode == 'enroll':
            cmd.add_argument('--rate', type=int, default=80, choices=range(1,81), metavar='1..80')
        else:
            cmd.add_argument('--out', required=True, type=Path)
            cmd.add_argument('--attempt', default=1, type=int)
        if mode == 'stage':
            cmd.add_argument('--period', default=5, choices=(5,), type=int)
            cmd.add_argument('--hold', default=60, choices=(60,), type=int)
            cmd.add_argument('--connections', default=128, type=int)
    args = parser.parse_args()
    check(re.fullmatch('[A-Za-z0-9-]{1,32}', args.run_id), 'Invalid run id')
    check(1 <= args.users <= 10000, 'Population must be between 1 and 10000')
    if args.command != 'enroll':
        check(1 <= args.attempt <= 12, 'Stage attempts must be in the range 1..12')
    if args.command == 'stage':
        check(1 <= args.connections <= 128, 'Transport limit must be between 1 and 128')
    return 0 if asyncio.run(execute(args)) else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, RuntimeError, sqlite3.Error, TimeoutError) as exc:
        sys.exit(str(exc))
