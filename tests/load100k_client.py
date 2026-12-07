#!/usr/bin/env python3
"""Measure independent paper traders on a disposable Lineholt Docker instance.

The app and the run guard must be forwarded to this machine's fixed loopback
ports. The guard proves possession of the run secret and reads each cohort
leader's newly created session from the same SQLite database. The runner has
no remote target option. Raw measurement files are private and contain no
cookies. The cookie digest permits an independent uniqueness audit.
"""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, wait
import csv
from dataclasses import dataclass
import gzip
import hashlib
import hmac
import http.client
from http.cookies import SimpleCookie
import ipaddress
import json
import math
import os
from pathlib import Path
import re
import secrets
import signal
import sys
import threading
import time
from urllib.parse import urlencode

APP_PORT = 18080
GUARD_PORT = 18081
ORIGIN = 'http://localhost:8080'
START = 1_000_000
BODY_LIMIT = 1 << 20


class Rejected(RuntimeError):
    """A control check, HTTP request or application assertion failed."""


class Stopped(Exception):
    """Another worker has already initiated a fail-fast shutdown."""


def require(condition, message):
    if not condition:
        raise Rejected(message)


def connect(port):
    connection = http.client.HTTPConnection('localhost', port, timeout=25)
    connection.connect()
    try:
        require(ipaddress.ip_address(connection.sock.getpeername()[0]).is_loopback,
                'The local tunnel resolved outside loopback')
    except BaseException:
        connection.close()
        raise
    return connection


def guard(run, key, session_digest=''):
    nonce = secrets.token_hex(24)
    query = urlencode({'run': run, 'nonce': nonce, 'session': session_digest})
    message = f'lineholt-load-v1|{run}|{nonce}|{session_digest}'.encode()
    expected = hmac.new(key, message, hashlib.sha256).hexdigest()
    conn = connect(GUARD_PORT)
    try:
        conn.request('GET', '/challenge?' + query)
        response = conn.getresponse()
        raw = response.read(4097)
        require(response.status == 200 and len(raw) <= 4096, 'Isolated run guard refused the challenge')
        answer = json.loads(raw)
        require(answer.get('scope') == 'isolated-lineholt-docker' and answer.get('run') == run
                and isinstance(answer.get('proof'), str) and hmac.compare_digest(answer['proof'], expected),
                'Could not verify the disposable Docker run')
    finally:
        conn.close()


@dataclass
class Trader:
    uid: int
    cookie: str = ''
    digest: str = ''
    began: int = 0
    ended: bool = False
    order_id: int = 0

    def cost(self):
        return 50 if self.uid % 4 < 2 else 51

    def shares(self):
        return {'yes': 0, 'no': 1} if self.uid % 4 == 1 else {'yes': 1, 'no': 0}


def wallet(data, available, reserved, positions):
    account = data['account']
    require((account['available'], account['reserved'], account['positions'])
            == (available, reserved, positions), 'Incorrect cash, reserve or position')
    require(account['reservedPositions'] == {'yes': 0, 'no': 0}, 'Unexpected held shares')


class Measurements:
    def __init__(self, args):
        self.args = args
        self.lock = threading.Lock()
        self.stop = threading.Event()
        self.reason = None
        self.wall = time.time_ns()
        self.mono = time.perf_counter_ns()
        self.http = Counter()
        self.hist = Counter()
        self.operations = {}
        self.counts = Counter()
        self.digests = set()
        self.open_requests = self.open_sessions = 0
        self.peak_requests = self.peak_sessions = 0
        self.first_request = self.last_request = 0
        self.started = self.finished = 0
        self.files = []
        self.requests = self.csv('requests.csv.gz', ['uid', 'op', 'start_ns', 'end_ns', 'status', 'ok'])
        self.sessions = self.csv('sessions.csv.gz', ['uid', 'start_ns', 'end_ns', 'completed', 'cookie_sha256'])
        self.rooms = self.csv('rooms.csv', ['first_uid', 'count', 'room_id'])

    def csv(self, name, header):
        path = self.args.out / name
        f = (gzip.open(path, 'xt', encoding='ascii', newline='', compresslevel=1)
             if name.endswith('.gz') else path.open('x', encoding='ascii', newline=''))
        self.files.append(f)
        writer = csv.writer(f)
        writer.writerow(header)
        return writer

    def clock(self):
        return self.wall + (time.perf_counter_ns() - self.mono)

    def fail(self, reason):
        with self.lock:
            if self.reason is None:
                self.reason = str(reason)[:260]
                print('Stopped:', self.reason, file=sys.stderr, flush=True)
            self.stop.set()

    def begin(self, trader, op):
        with self.lock:
            if self.stop.is_set():
                raise Stopped()
            at = self.clock()
            if op == 'session':
                trader.began = at
                self.started += 1
                self.open_sessions += 1
                self.peak_sessions = max(self.peak_sessions, self.open_sessions)
            self.open_requests += 1
            self.peak_requests = max(self.peak_requests, self.open_requests)
            if not self.first_request:
                self.first_request = at
            return at

    def response_end(self):
        with self.lock:
            at = self.clock()
            self.last_request = at
            self.open_requests -= 1
            return at

    def finish_request(self, uid, op, start, end, status, ok):
        with self.lock:
            self.requests.writerow((uid, op, start, end, status, int(ok)))
            self.http[status] += 1
            self.hist[(end - start + 999_999) // 1_000_000] += 1
            item = self.operations.setdefault(op, Counter())
            item['attempts'] += 1
            item['successes' if ok else 'failures'] += 1
            if ok and op in ('seed_trade', 'peer_taker', 'placement'):
                self.counts[op] += 1

    def finish_session(self, trader, ok):
        with self.lock:
            if not trader.began or trader.ended:
                return
            trader.ended = True
            self.sessions.writerow((trader.uid, trader.began, self.clock(), int(ok), trader.digest))
            self.open_sessions -= 1
            self.finished += int(ok)

    def admit(self, trader, cookie):
        digest = hashlib.sha256(cookie.encode('ascii')).hexdigest()
        with self.lock:
            require(digest not in self.digests, 'Duplicate browser session')
            self.digests.add(digest)
        trader.cookie, trader.digest = cookie, digest

    def room(self, first, size, room):
        with self.lock:
            self.rooms.writerow((first, size, room))
            self.counts['rooms'] += 1

    def report(self):
        for f in self.files:
            f.close()
        end = self.clock()
        start = self.first_request or self.wall
        seconds = (end - start) / 1e9
        total = sum(self.http.values())
        failures = sum(v['failures'] for v in self.operations.values())
        ordered = sorted(self.hist.items())

        def percentile(fraction):
            target = math.ceil(fraction * total)
            counted = 0
            for ms, n in ordered:
                counted += n
                if counted >= target:
                    return ms
            return None

        record = dict(run_id=self.args.run_id, phase=self.args.phase, first_uid=self.args.first,
                      target_sessions=self.args.sessions, started_sessions=self.started,
                      completed_sessions=self.finished, unique_cookies=len(self.digests), requests=total,
                      http_200=self.http[200], failures=failures, successes=total-failures,
                      start_ns=start, end_ns=end, wall_seconds=seconds, workers=self.args.workers,
                      room_size=self.args.room_size, rooms_in_flight=self.args.rooms_in_flight,
                      rooms_created=self.counts['rooms'], peer_trades=self.counts['peer_taker'],
                      seed_trades=self.counts['seed_trade'], placement_bids=self.counts['placement'],
                      operations=self.operations, http_statuses=self.http, latency_ms_ceiling=self.hist,
                      p50_ms_ceiling=percentile(.5), p95_ms_ceiling=percentile(.95),
                      p99_ms_ceiling=percentile(.99), peak_requests=self.peak_requests,
                      peak_sessions=self.peak_sessions, requests_per_second=total/seconds if seconds else 0,
                      interval_clock='Unix ns calibrated at startup, elapsed monotonic; half-open intervals',
                      stop_reason=self.reason)
        with (self.args.out / 'step.json').open('x', encoding='utf-8') as f:
            json.dump(record, f, indent=2, sort_keys=True)
            f.write('\n')
        print(json.dumps({k: record[k] for k in ('run_id', 'phase', 'completed_sessions', 'requests',
                         'failures', 'peer_trades', 'seed_trades', 'peak_requests', 'peak_sessions',
                         'p95_ms_ceiling', 'requests_per_second', 'stop_reason')}), flush=True)
        return self.reason is None and self.finished == self.args.sessions and not failures


class Run:
    def __init__(self, args, key, metrics, workers):
        self.args, self.key, self.m, self.workers = args, key, metrics, workers
        self.local = threading.local()
        self.connections = []
        self.conn_lock = threading.Lock()

    def request(self, trader, op, path, body, validate):
        encoded = None if body is None else json.dumps(body, separators=(',', ':')).encode('utf-8')
        headers = {'Origin': ORIGIN, 'Content-Type': 'application/json'}
        if trader.cookie:
            headers['Cookie'] = 'lineholt_session=' + trader.cookie
        begin = self.m.begin(trader, op)
        end = status = 0
        ok = False
        try:
            conn = getattr(self.local, 'connection', None)
            if conn is None or conn.sock is None:
                conn = connect(APP_PORT)
                self.local.connection = conn
                with self.conn_lock:
                    self.connections.append(conn)
            conn.request('GET' if encoded is None else 'POST', path, encoded, headers)
            response = conn.getresponse()
            status = response.status
            raw = response.read(BODY_LIMIT + 1)
            end = self.m.response_end()
            require(len(raw) <= BODY_LIMIT, 'App response exceeded the bounded read')
            data = json.loads(raw)
            if status != 200:
                detail = str(data.get('error', 'app error'))[:100] if isinstance(data, dict) else 'app error'
                raise Rejected(f'HTTP {status} {detail}')
            result = validate(data, response)
            ok = True
            return result
        except Exception as error:
            self.m.fail(f'uid {trader.uid} {op}: {type(error).__name__}: {error}')
            raise
        finally:
            if not end:
                end = self.m.response_end()
            self.m.finish_request(trader.uid, op, begin, end, status, ok)

    def session(self, person):
        def check(data, response):
            wallet(data, START, 0, {'yes': 0, 'no': 0})
            cookies = SimpleCookie()
            cookies.load(response.getheader('Set-Cookie') or '')
            session = cookies.get('lineholt_session')
            require(session and re.fullmatch('[a-f0-9]{64}', session.value)
                    and session['httponly'] and session['path'] == '/', 'Invalid session cookie')
            self.m.admit(person, session.value)
        return self.request(person, 'session', '/api/session', {}, check)

    def command(self, person, suffix, kind, **fields):
        return {'type': kind, 'requestId': f'lt-{self.args.run_id}-{person.uid}-{suffix}', **fields}

    def wave(self, people, action):
        if self.m.stop.is_set():
            raise Stopped()
        futures = [self.workers.submit(action, p) for p in people]
        wait(futures)
        for f in futures:
            f.result()

    def cohort(self, first, count):
        if self.m.stop.is_set():
            return
        people = [Trader(n) for n in range(first, first+count)]
        lead = people[0]
        try:
            self.workers.submit(self.session, lead).result()
            guard(self.args.run_id, self.key, lead.digest)
            create = dict(requestId=f'lt-{self.args.run_id}-{first}-publish',
                          title=f'Lineholt cohort {self.args.run_id} {first}',
                          question='Do the synthetic paper desks complete the exercise?',
                          rules='This private load cohort stays open while its independent balances are audited.',
                          source='/geography/evidence.json', closeAt=int(time.time()) + 3*86400)
            def published(data, _):
                meta = data['meta']
                require(meta['title'] == create['title'] and meta['isCreator']
                        and meta['status'] == 'open' and re.fullmatch('[a-f0-9]{24}', meta['id']),
                        'Published cohort metadata does not match')
                return meta['id']
            room = self.workers.submit(self.request, lead, 'publish', '/api/events', create, published).result()
            self.m.room(first, count, room)
            path = '/api/events/' + room

            def enter(p):
                if p is not lead:
                    self.session(p)
                def book(data, _):
                    bids = data['market']['book']['yes']['bids']
                    asks = data['market']['book']['yes']['asks']
                    require(data['meta']['id'] == room and data['meta']['tradedShares'] == 0
                            and bids[0] == {'price':49, 'quantity':100}
                            and asks[0] == {'price':51, 'quantity':100}, 'Opening book differs')
                    wallet(data, START, 0, {'yes':0, 'no':0})
                self.request(p, 'read_book', path, None, book)
            self.wave(people, enter)

            def trade(p):
                role = p.uid % 4
                maker, taker = role == 0, role == 1
                outcome, price = ('no' if taker else 'yes'), p.cost()
                def matched(data, _):
                    wallet(data, START-price, 50 if maker else 0,
                           {'yes':0, 'no':0} if maker else p.shares())
                    if maker:
                        require(len(data['orders']) == 1 and data['orders'][0]['remaining'] == 1
                                and data['orders'][0]['price'] == 50, 'Peer quote did not rest')
                    else:
                        require(not data['orders'] and data['chart'][-1]['price'] == price
                                and data['chart'][-1]['quantity'] == 1, 'Fill does not match actual tape')
                self.request(p, 'peer_maker' if maker else 'peer_taker' if taker else 'seed_trade',
                             path+'/action', self.command(p,'trade','order',side='buy',outcome=outcome,
                                                        price=price,quantity=1), matched)
            self.wave([p for p in people if p.uid % 4 != 1], trade)
            self.wave([p for p in people if p.uid % 4 == 1], trade)

            def finish(p):
                available = START-p.cost()
                def rest(data, _):
                    wallet(data, available-3, 3, p.shares())
                    orders = data['orders']
                    require(len(orders)==1 and orders[0]['side']=='buy' and orders[0]['outcome']=='yes'
                            and orders[0]['price']==1 and orders[0]['remaining']==3, 'Resting order differs')
                    p.order_id = orders[0]['id']
                self.request(p,'rest',path+'/action',
                             self.command(p,'rest','order',side='buy',outcome='yes',price=1,quantity=3),rest)
                def cancelled(data, _):
                    wallet(data, available, 0, p.shares())
                    require(not data['orders'], 'Cancellation left an open order')
                self.request(p,'cancel',path+'/action',self.command(p,'cancel','cancel',orderId=p.order_id),cancelled)
                if p.uid % 10 == 0:
                    def placed(data, _):
                        placement = data['placement']
                        require((placement['filled'],placement['remaining'],placement['premium'])
                                == (1_000_000,0,32_500), 'Fictional placement did not balance')
                        own = [b for b in placement['bids'] if b['own']]
                        require(len(own)==1 and own[0]['amount']==300_000 and own[0]['rateBps']==350,
                                'Wrong desk indication')
                    self.request(p,'placement','/api/action',self.command(p,'bid','bid',amount=300_000,rateBps=350),placed)
                def portfolio(data, _):
                    cancelled(data, None)
                    require(data['meta']['id'] == room and data['meta']['tradedShares'] == count*3//4
                            and data['market']['status']=='open', 'Final room or executed share volume differs')
                    if p is lead:
                        prints = Counter((v['price'],v['quantity']) for v in data['chart'])
                        require(prints == {(50,1):count//4,(51,1):count//2}, 'Final trade tape differs')
                self.request(p,'portfolio',path,None,portfolio)
                self.m.finish_session(p, True)
            self.wave(people, finish)
        except Stopped:
            pass
        except Exception as error:
            self.m.fail(f'cohort {first}: {type(error).__name__}: {error}')
        finally:
            for p in people:
                self.m.finish_session(p, False)

    def close(self):
        for conn in self.connections:
            conn.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--run-id', required=True)
    parser.add_argument('--phase', required=True, type=int)
    parser.add_argument('--first', required=True, type=int)
    parser.add_argument('--sessions', required=True, type=int)
    parser.add_argument('--workers', type=int, default=24)
    parser.add_argument('--rooms-in-flight', type=int, default=2)
    parser.add_argument('--room-size', type=int, default=100)
    parser.add_argument('--out', required=True, type=Path)
    args = parser.parse_args()
    require(re.fullmatch(r'[A-Za-z0-9-]{1,32}',args.run_id), 'Invalid run ID')
    require(4 <= args.room_size <= 200 and args.room_size%4==0 and args.first>=0 and args.first%4==0
            and args.sessions>=4 and args.sessions%4==0 and args.first+args.sessions <= 100_000,
            'Session ranges and room size must use complete groups of four up to 100,000 profiles')
    require(1<=args.workers<=64 and 1<=args.rooms_in_flight<=8 and 0<args.phase<=100_000,
            'Worker, cohort or phase bound exceeded')
    token = os.environ.get('LINEHOLT_LOAD_TOKEN', '')
    require(re.fullmatch('[a-f0-9]{64}',token), 'Set the private run token from the isolated target')
    key = bytes.fromhex(token)
    guard(args.run_id,key)
    os.umask(0o077)
    args.out.mkdir(mode=0o700, parents=True, exist_ok=True)
    for name in ('requests.csv.gz','sessions.csv.gz','rooms.csv','step.json'):
        require(not (args.out/name).exists(), 'Use a new output directory')
    metrics = Measurements(args)
    # Signal handlers avoid taking a lock while Python is executing inside that lock.
    def stop(sig, _):
        metrics.stop.set()
        if metrics.reason is None:
            metrics.reason = f'Interrupted by signal {sig}'
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    try:
        with ThreadPoolExecutor(max_workers=args.workers) as workers:
            runner = Run(args,key,metrics,workers)
            try:
                with ThreadPoolExecutor(max_workers=args.rooms_in_flight) as coordinators:
                    jobs = [coordinators.submit(runner.cohort, n, min(args.room_size,args.first+args.sessions-n))
                            for n in range(args.first,args.first+args.sessions,args.room_size)]
                    for job in jobs:
                        job.result()
            finally:
                runner.close()
    except Exception as error:
        metrics.fail(f'runner: {type(error).__name__}: {error}')
    return 0 if metrics.report() else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, Rejected, ValueError) as error:
        sys.exit(str(error))
