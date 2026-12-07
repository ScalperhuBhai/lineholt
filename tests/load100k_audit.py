"""Audit a completed checkpoint of the isolated Lineholt cohort workload in one read-only SQLite snapshot."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sqlite3


COHORT = 100
START = 1_000_000  # Integer cents per new visitor wallet, separately in each paper desk.
HOUSE = '@seed'
FLOW = '@flow'
SEED_CASH = 1_000_000
SEED_PAIRS = 5_000
PRACTICE_CASH = 500_000_000  # Each of two automatic desks in an hourly practice room.
PRACTICE_PAIRS = 2_000_000    # Each automatic desk's initial complete pairs.
ZERO = {'yes': 0, 'no': 0}


def fingerprint(scope, action):
    payload = json.dumps([scope, action], ensure_ascii=False, separators=(',', ':')).encode()
    return hashlib.sha256(payload).digest()


def buy(outcome, price, quantity):
    return {'type': 'order', 'side': 'buy', 'outcome': outcome, 'price': price, 'quantity': quantity}


def profile(uid):
    kind = uid % 4
    return ('no' if kind == 1 else 'yes', 50 if kind < 2 else 51)


class Audit:
    def __init__(self, db, run_id, expected):
        self.db = db
        self.run_id = run_id
        self.expected = expected
        self.checks = Counter()
        self.failures = Counter()
        self.count = Counter(dict.fromkeys((
            'cohortRooms', 'practiceRooms', 'cohortRequests', 'cancellations',
            'peerMatchedTrades', 'peerMatchedShares', 'seedMatchedTrades', 'seedMatchedShares',
        ), 0))
        self.ledger = Counter()
        self.pattern = re.compile(r'lt-' + re.escape(run_id) + r'-(0|[1-9][0-9]*)-(publish|trade|rest|cancel|bid)\Z')
        self.owner_uid = {}
        self.uid_owner = {}
        self.room_ids = {}
        self.positions = set()
        self.private_bidders = set()
        self.private_claims = set()
        self.reserves = Counter()

    def want(self, name, condition):
        self.checks[name] += 1
        if not condition:
            self.failures[name] += 1
        return condition

    def operations(self, room_id, room, first):
        last = first + COHORT
        ops = {}
        # Each accepted action is committed with SHA-256 of Rust's (scope, action) serialization.
        # Ten seed IDs precede the trading wave. The subsequent wave opens the low bids.
        cancel_hashes = {fingerprint(room_id, {'type': 'cancel', 'orderId': i})
                         for i in range(11 + COHORT, 11 + 2 * COHORT)}
        cancelled = set()
        trade_hashes = {(o,p): fingerprint(room_id, buy(o,p,1)) for o,p in [profile(i) for i in range(4)]}
        rest_hash = fingerprint(room_id, buy('yes', 1, 3))
        listing = room['listing']
        for owner, request_id, digest in self.db.execute(
                'SELECT owner,request_id,digest FROM community_requests WHERE room=?', (room_id,)):
            self.count['cohortRequests'] += 1
            parsed = self.pattern.fullmatch(request_id)
            if not self.want('request IDs belong to this cohort run', bool(parsed)):
                continue
            uid, op = int(parsed[1]), parsed[2]
            if not self.want('request UID belongs to its room', first <= uid < last and uid < self.expected):
                continue
            self.want('one distinct database wallet per assigned UID',
                      self.owner_uid.setdefault(owner, uid) == uid and self.uid_owner.setdefault(uid, owner) == owner)
            seen = ops.setdefault(uid, set())
            self.want('each operation has one committed receipt', op not in seen)
            seen.add(op)
            if op == 'trade':
                self.want('trade payload matches assigned side, price and single share', digest == trade_hashes[profile(uid)])
            elif op == 'rest':
                self.want('resting order payload is three shares at one cent', digest == rest_hash)
            elif op == 'cancel':
                self.want('each cancellation references a distinct low bid after the trading wave',
                          digest in cancel_hashes and digest not in cancelled)
                cancelled.add(digest)
                self.count['cancellations'] += 1
            elif op == 'publish':
                publication = {'requestId': request_id, **{k:listing[k] for k in ['title','question','rules','source','closeAt']}}
                self.want('first cohort trader published the corresponding room',
                          uid == first and owner == listing['creator'] and digest == fingerprint('publish', publication))
        for uid in range(first,last):
            required = {'trade','rest','cancel'} | ({'publish'} if uid == first else set())
            self.want('each trader has the required accepted operations', ops.get(uid) == required)

    def room_accounting(self, room, practice):
        cash_by_owner = Counter()
        held_by_owner = Counter()
        order_ids = set()
        for order in room['orders']:
            owner, side, outcome = order['owner'], order['side'], order['outcome']
            self.want('orders are unique positive open quantities at valid prices',
                      order['id'] not in order_ids and 0 < order['remaining'] <= order['quantity']
                      and 0 < order['price'] < 100 and side in ('buy','sell') and outcome in ZERO)
            order_ids.add(order['id'])
            self.want('open order owner has a position record', owner in room['participants'])
            if side == 'buy':
                cash_by_owner[owner] += order['price'] * order['remaining']
            else:
                held_by_owner[owner,outcome] += order['remaining']
        escrow = room['escrow']
        totals = Counter()
        for owner, position in room['participants'].items():
            for side in ZERO:
                owned, held = position['owned'][side], position['held'][side]
                self.want('owned and reserved shares reconcile to live sell orders',
                          0 <= held <= owned and held == held_by_owner[owner,side])
                totals[side] += owned
            if owner not in (HOUSE,FLOW):
                self.reserves[owner] += cash_by_owner[owner]
        self.want('both legs of every binary pair have 100 cents of escrow',
                  escrow >= 0 and 100 * totals['yes'] == escrow == 100 * totals['no'])
        desks = {HOUSE: room['house']}
        if practice:
            desks[FLOW] = room['practice']['flow']
            self.want('each autonomous room conserves its independent opening allocation',
                      sum(c['available'] + c['reserved'] for c in desks.values()) + escrow ==
                      2 * (PRACTICE_CASH + 100 * PRACTICE_PAIRS))
        prefix = 'practice' if practice else 'cohort'
        self.ledger[prefix+'EscrowCents'] += escrow
        self.ledger[prefix+'OpeningCents'] += (2*(PRACTICE_CASH + 100*PRACTICE_PAIRS) if practice
                                               else SEED_CASH + 100*SEED_PAIRS)
        for owner, cash in desks.items():
            self.want('automatic desk buy reservations match its open orders',
                      cash['available'] >= 0 and cash['reserved'] >= 0 and cash['reserved'] == cash_by_owner[owner])
            self.ledger[prefix+'DeskAvailableCents'] += cash['available']
            self.ledger[prefix+'DeskReservedCents'] += cash['reserved']

    def check_rooms(self):
        title_pattern = re.compile('Lineholt cohort ' + re.escape(self.run_id) + r' (0|[1-9][0-9]*)\Z')
        for room_id, raw, creator, settled in self.db.execute('SELECT id,body,creator,settled FROM community_rooms'):
            room = json.loads(raw)
            listing = room['listing']
            self.want('room identity and settlement metadata match its body',
                      listing['id'] == room_id and listing['creator'] == creator and bool(settled) == (room['result'] is not None))
            practice = room.get('practice') is not None
            self.room_accounting(room, practice)
            if practice:
                self.count['practiceRooms'] += 1
                self.want('automatic practice books have no workload traders',
                          creator == '@practice' and not (set(room['participants']) - {HOUSE,FLOW}))
                continue
            match = title_pattern.fullmatch(listing['title'])
            if not self.want('all community rooms belong to the isolated run', bool(match)):
                continue
            first = int(match[1])
            self.count['cohortRooms'] += 1
            if not self.want('unique contiguous 100-visitor cohorts',
                             first % COHORT == 0 and first + COHORT <= self.expected and first not in self.room_ids):
                continue
            self.room_ids[first] = room_id
            self.operations(room_id, room, first)
            self.want('cohort stayed unsettled and all commands changed its version',
                      room['result'] is None and room['version'] == 1 + 3*COHORT and room['next_id'] == 11 + 2*COHORT)
            chart = room['chart']  # A cohort creates 75 prints, below the engine's 512-print retention limit.
            sizes, prints = Counter(), Counter()
            for trade in chart:
                self.want('complete retained chart contains only single-share fills at 50 or 51',
                          trade['quantity'] == 1 and trade['price'] in (50,51))
                sizes[trade['price']] += trade['quantity']
                prints[trade['price']] += 1
            self.want('independently counted prints agree with room volume',
                      sizes == {50:COHORT//4,51:COHORT//2} and sum(sizes.values()) == room['volume'])
            self.count.update(peerMatchedTrades=prints[50], peerMatchedShares=sizes[50],
                              seedMatchedTrades=prints[51], seedMatchedShares=sizes[51])
            self.want('complete pairs issued only for complementary peer buys', room['escrow'] == 100*(SEED_PAIRS+sizes[50]))
            self.want('seed receives exactly the cash from the 51-cent fills',
                      sum(room['house'].values()) == SEED_CASH + 51*sizes[51])
            participants = room['participants']
            self.want('seed starts with equal pairs and supplies the 51-cent Yes shares',
                      participants.get(HOUSE, {}).get('owned') == {'yes':SEED_PAIRS-sizes[51], 'no':SEED_PAIRS})
            self.want('each cohort book contains only its original seed ladder',
                      all(o['owner'] == HOUSE and o['outcome'] == 'yes' for o in room['orders']) and
                      sorted((o['side'],o['price'],o['remaining']) for o in room['orders']) ==
                      sorted([('buy',49-i,q) for i,q in enumerate([100,150,200,250,300])] +
                             [('sell',51+i,q-(sizes[51] if i == 0 else 0)) for i,q in enumerate([100,150,200,250,300])]))
            self.want('each visitor appears once in its assigned cohort', len(participants) == COHORT+1)
            for owner, p in participants.items():
                if owner == HOUSE:
                    continue
                uid = self.owner_uid.get(owner)
                if not self.want('position belongs to a distinct participating session',
                                 uid is not None and first <= uid < first+COHORT and owner not in self.positions):
                    continue
                outcome, _ = profile(uid)
                self.want('each visitor acquired exactly one assigned share and holds no reserve',
                          p['owned'] == {**ZERO, outcome:1} and p['held'] == ZERO)
                self.positions.add(owner)

    def check_wallets(self):
        funded = set()
        for owner, available, reserved in self.db.execute('SELECT owner,available,reserved FROM community_wallets'):
            funded.add(owner)
            self.ledger['visitorAvailableCents'] += available
            self.ledger['visitorReservedCents'] += reserved
            uid = self.owner_uid.get(owner)
            self.want('wallet cash matches the executed price and all released reservations',
                      uid is not None and available == START-profile(uid)[1] and reserved == self.reserves[owner] == 0)
        self.want('funded wallets equal trading identities', funded == set(self.owner_uid))
        self.ledger['visitorOpeningCents'] = len(funded) * START
        materialized = set()
        for owner, room_id, raw in self.db.execute('SELECT owner,room,holdings FROM community_portfolios'):
            uid = self.owner_uid.get(owner)
            if not self.want('each portfolio row maps to one enrolled visitor and room',
                             uid is not None and room_id == self.room_ids.get(uid//COHORT*COHORT) and owner not in materialized):
                continue
            materialized.add(owner)
            expected = {'positions':{**ZERO,profile(uid)[0]:1},'reservedPositions':ZERO,'reservedCash':0,'openOrders':0}
            self.want('materialized portfolio equals the authoritative room position', json.loads(raw) == expected)
        self.want('all traders have their portfolio projection', materialized == self.positions)

    def check_sessions(self):
        session_count = 0
        members = set()
        for key, raw in self.db.execute('SELECT id,state FROM sessions'):
            session_count += 1
            owner = key.hex()
            if owner in self.owner_uid: members.add(owner)
            state = json.loads(raw)
            wallet, book = state['account'], state['placement']
            self.ledger['mesaAvailableCents'] += wallet['available']
            self.ledger['mesaReservedCents'] += wallet['reserved']
            self.want('private Mesa wallets remain fully funded with zero starting or reserved shares',
                      wallet['available'] == START and wallet['reserved'] == 0 and wallet['positions'] == ZERO
                      and wallet['reservedPositions'] == ZERO and state['orders'] == [] and state['market']['chart'] == [])
            bids = [b for b in book['bids'] if b['own']]
            uid = self.owner_uid.get(owner)
            should_bid = uid is not None and uid%10 == 0
            if bids:
                self.private_bidders.add(owner)
            self.want('every tenth enrolled visitor places precisely the prescribed paper line',
                      bool(bids) == should_bid and (not bids or (len(bids)==1 and bids[0]['amount']==300000
                      and bids[0]['rateBps']==350 and bids[0]['premium']==10500)))
            self.want('placement allocation and annual premium agree', book['limit']==1_000_000
                      and book['filled']==(1_000_000 if should_bid else 700_000) and book['remaining']==book['limit']-book['filled']
                      and book['premium']==(32500 if should_bid else 22000) and state['version']==1+int(should_bid))
        self.count['databaseSessions'] = session_count
        self.count['uniqueSessions'] = len(members)
        self.ledger['mesaOpeningCents'] = session_count * START
        self.want('fresh isolated database contains exactly the checkpoint sessions',
                  len(members)==session_count==self.expected and members == set(self.owner_uid))
        self.want('complete contiguous UID range with unique session keys',
                  len(self.uid_owner)==self.expected and len(self.owner_uid)==self.expected and
                  all(i in self.uid_owner for i in range(self.expected)))
        bid_digest = fingerprint('mesa', {'type':'bid','amount':300000,'rateBps':350})
        for key, request_id, digest in self.db.execute('SELECT session_id,request_id,digest FROM actions'):
            owner = key.hex()
            uid = self.owner_uid.get(owner)
            self.want('private command receipts bind a unique actual desk bid and session',
                      uid is not None and request_id==f'lt-{self.run_id}-{uid}-bid' and digest==bid_digest
                      and owner not in self.private_claims)
            self.private_claims.add(owner)
        self.want('every stored bid has its unique committed command', self.private_claims == self.private_bidders)
        featured, = self.db.execute('SELECT count(*) FROM featured_accounts').fetchone()
        self.want('isolated workload has no unrelated private Los Angeles balances', featured == 0)

    def report(self):
        self.check_rooms()
        self.check_wallets()
        self.check_sessions()
        counted, = self.db.execute('SELECT count(*) FROM community_requests').fetchone()
        self.want('every committed shared request belongs to an audited cohort', counted == self.count['cohortRequests'])
        self.want('all cohort rooms and all participants traded',
                  len(self.room_ids)==self.expected//COHORT and len(self.positions)==self.expected)
        self.want('expected cumulative fills, cancellations and placements',
                  self.count['peerMatchedTrades']==self.expected//4 and self.count['seedMatchedTrades']==self.expected//2
                  and self.count['cancellations']==self.expected and len(self.private_bidders)==self.expected//10)
        ledgers = {}
        for label, prefix in [('community seed','cohort'),('autonomous practice','practice')]:
            ledgers[label] = dict(openingCents=self.ledger[prefix+'OpeningCents'],
                                  deskAvailableCents=self.ledger[prefix+'DeskAvailableCents'],
                                  deskReservedCents=self.ledger[prefix+'DeskReservedCents'],
                                  collateralCents=self.ledger[prefix+'EscrowCents'])
        visitors = {k:self.ledger['visitor'+k[0].upper()+k[1:]] for k in ['openingCents','availableCents','reservedCents']}
        mesa = {k:self.ledger['mesa'+k[0].upper()+k[1:]] for k in ['openingCents','availableCents','reservedCents']}
        ledgers.update({'community visitors':visitors,'private Mesa':mesa})
        opening = sum(d['openingCents'] for d in ledgers.values())
        final = sum(v for d in ledgers.values() for k,v in d.items() if k!='openingCents')
        self.want('stored cash plus locked collateral equals all opening allocations', opening==final)
        return {'schema':'lineholt.load-audit.v1','runId':self.run_id,'expectedSessions':self.expected,
                'ok':not self.failures, **self.count,'traderSessions':len(self.positions),'placements':len(self.private_bidders),
                'creditConservation':{'initialCents':opening,'finalCents':final,'deltaCents':final-opening,'ledgers':ledgers},
                'checks':{k:k not in self.failures for k in self.checks},'failureCounts':dict(self.failures)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('database', type=Path, help='SQLite database or consistent snapshot including its WAL')
    parser.add_argument('--run-id', required=True)
    parser.add_argument('--expected-sessions', type=int, required=True, help='cumulative completed visitors, in full cohorts of 100')
    parser.add_argument('--output', type=Path, help='write aggregate JSON to this file; defaults to stdout')
    args = parser.parse_args()
    if args.expected_sessions <= 0 or args.expected_sessions % COHORT:
        parser.error('expected sessions must be a positive multiple of 100')
    if not re.fullmatch(r'[A-Za-z0-9_-]{1,48}',args.run_id):
        parser.error('run ID must contain 1–48 letters, digits, underscores or hyphens')
    uri = args.database.resolve().as_uri() + '?mode=ro'
    with sqlite3.connect(uri, uri=True, timeout=20) as db:
        db.execute('PRAGMA query_only=ON')
        db.execute('BEGIN')
        result = Audit(db,args.run_id,args.expected_sessions).report()
    text = json.dumps(result,indent=2,sort_keys=True) + '\n'
    if args.output: args.output.write_text(text,encoding='utf-8')
    else: print(text,end='')
    return 0 if result['ok'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
