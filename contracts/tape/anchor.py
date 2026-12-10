"""Publish bounded batches from the paper engine's transactionally committed SQLite outbox."""
import argparse
import contextlib
import fcntl
import json
import os
from pathlib import Path
import secrets
import signal
import sqlite3
import subprocess
import time
from urllib.error import URLError
from urllib.request import Request, urlopen

from wire import ARTIFACT, BATCH, ZERO_ADDRESS, Batch, fixed, hx, keccak, require, runtime, u


class RpcError(RuntimeError):
    pass


class RPC:
    """JSON-RPC over one or more public endpoints of the same chain.

    Calls stay on the endpoint that last answered. When it fails (transport error or an RPC
    error such as a pruned-state reply), the next endpoint is tried; five minutes after a
    failover, calls return to the first endpoint. Every endpoint must
    report the same chain and genesis block; the worker checks both before each step."""

    def __init__(self, urls):
        self.urls = [u.strip() for u in (urls.split(',') if isinstance(urls, str) else urls) if u.strip()]
        require(self.urls, 'no RPC endpoint configured')
        self.index, self.moved = 0, 0.0

    @property
    def url(self):
        return self.urls[self.index]

    def once(self, url, method, params):
        body = json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params}).encode()
        try:
            with urlopen(Request(url,body,{'Content-Type':'application/json','User-Agent':'Lineholt-TradeTape/2'}),timeout=20) as response:
                reply = json.load(response)
        except (OSError, URLError, ValueError):
            raise RpcError(f'{method} unavailable') from None
        if not isinstance(reply, dict):
            raise RpcError(f'{method} malformed reply')
        if 'error' in reply:
            error = reply['error'] if isinstance(reply['error'], dict) else {}
            raise RpcError(f'{method} RPC error {error.get("code")}')
        if 'result' not in reply:
            raise RpcError(f'{method} malformed reply')
        return reply['result']

    def __call__(self, method, *params):
        # Return to the first (preferred) endpoint a few minutes after a failover.
        if self.index and time.monotonic() - self.moved > 300:
            self.index = 0
        failure = None
        for step in range(len(self.urls)):
            index = (self.index + step) % len(self.urls)
            try:
                result = self.once(self.urls[index], method, params)
            except RpcError as error:
                failure = error
                continue
            if index != self.index:
                self.index, self.moved = index, time.monotonic()
            return result
        raise failure


def env_int(name, default=None, minimum=0):
    val = int(os.environ[name] if default is None else os.getenv(name, str(default)))
    require(val >= minimum, 'invalid setting '+name)
    return val


def cast(*args, env=None):
    command = [os.getenv('TAPE_CAST','cast'),*map(str,args)]
    p = subprocess.run(command,capture_output=True,env=env,timeout=60)
    require(p.returncode == 0, 'cast operation failed: '+args[0])
    return p.stdout.decode().strip()


def contract_address(sender, nonce):
    raw = fixed(sender,20)
    n = (bytes([0x80]) if nonce == 0 else bytes([nonce]) if nonce < 128 else
         bytes([0x80+(nonce.bit_length()+7)//8])+nonce.to_bytes((nonce.bit_length()+7)//8,'big'))
    envelope = b'\x94' + raw + n
    return hx(keccak(bytes([0xc0+len(envelope)])+envelope)[-20:])


def put_json(path, data):
    tmp = path.with_suffix('.writing')
    with tmp.open('w') as out:
        json.dump(data,out)
        out.flush()
        os.fsync(out.fileno())
    os.replace(tmp,path)
    fd = os.open(path.parent,os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def init_local(rpc, settings, db):
    require(int(rpc('eth_chainId'),16) == settings.chain == 31337 and
            'anvil' in rpc('web3_clientVersion').lower(),'local initialization needs Anvil 31337')
    folder = settings.folder
    keyfile, passwordfile = folder/'dev-recorder', folder/'dev-password'
    if not passwordfile.exists():
        passwordfile.write_text(secrets.token_hex(32))
    if not keyfile.exists():
        cast('wallet','new',str(folder),'dev-recorder',env={**os.environ,'CAST_PASSWORD':passwordfile.read_text()})
    recorder = cast('wallet','address','--keystore',keyfile,'--password-file',passwordfile).lower()
    fixed(recorder,20)
    cfg = db.execute('SELECT chain_id,contract FROM tape_config WHERE id=1').fetchone()
    require(cfg and cfg['chain_id'] in (None,31337), 'database belongs to another chain')
    manifest = folder/'dev-deployment.json'
    if not manifest.exists():
        require(not cfg['contract'], 'local engine already bound; restore its original tape state directory')
        sender = rpc('eth_accounts')[-1].lower()
        nonce = int(rpc('eth_getTransactionCount', sender, 'pending'),16)
        put_json(manifest, {'recorder':recorder,'sender':sender,'nonce':nonce,'address':contract_address(sender,nonce)})
    plan = json.loads(manifest.read_text())
    require(plan['recorder'] == recorder and cfg['contract'] in (None,plan['address']), 'local deployment identity differs')
    code = rpc('eth_getCode',plan['address'],'latest')
    if code == '0x':
        require(not plan.get('deployed') and not cfg['contract'], 'restore the matching local chain volume')
        nonce_now = int(rpc('eth_getTransactionCount',plan['sender'],'latest'),16)
        require(nonce_now == plan['nonce'],'local deployer nonce changed')
        tx = rpc('eth_sendTransaction',{'from':plan['sender'],'nonce':hex(plan['nonce']),
                   'data':ARTIFACT['creation']+fixed(recorder,20).rjust(32,b'\0').hex(),'gas':hex(2_000_000)})
        for _ in range(30):
            receipt = rpc('eth_getTransactionReceipt',tx)
            if receipt:
                break
            time.sleep(1)
        require(receipt and int(receipt['status'],16)==1 and receipt['contractAddress'].lower()==plan['address'],
                'local deployment unresolved')
    if not plan.get('deployed'):
        require(rpc('eth_getCode',plan['address'],'latest').lower()==runtime(recorder),'local bytecode differs')
        rpc('anvil_setBalance',recorder,hex(10**20))
        put_json(manifest,{**plan,'deployed':True})
    settings.recorder, settings.contract = recorder,plan['address']
    settings.keystore,settings.password = keyfile,passwordfile


class Settings:
    def __init__(self):
        self.chain = env_int('TAPE_CHAIN_ID')
        require(self.chain in (31337,421614),'unsupported chain')
        self.contract = os.getenv('TAPE_CONTRACT','').lower()
        self.recorder = os.getenv('TAPE_RECORDER','').lower()
        self.keystore, self.password = os.getenv('TAPE_KEYSTORE'),os.getenv('TAPE_PASSWORD_FILE')
        self.db = Path(os.environ['TAPE_DB']).resolve()
        self.folder = Path(os.getenv('TAPE_STATE_DIR',str(self.db.parent/'tape-worker')))
        self.cap = env_int('TAPE_DAILY_CAP_WEI',minimum=1)
        self.tx_cap = env_int('TAPE_MAX_TX_PER_DAY',144,minimum=1)
        self.auto_tx_cap = env_int('TAPE_MAX_BACKGROUND_TX_PER_DAY',max(1,self.tx_cap//4))
        self.auto_cap = env_int('TAPE_BACKGROUND_CAP_WEI',self.cap//4)
        self.minimum = env_int('TAPE_MIN_BALANCE_WEI',minimum=1)
        self.confirmations = env_int('TAPE_CONFIRMATIONS',3,minimum=1)
        self.genesis = env_int('TAPE_GENESIS_BLOCK',0)
        self.period = env_int('TAPE_POLL_SECONDS',3,minimum=1)


JOURNAL = """CREATE TABLE IF NOT EXISTS tape_tx_journal(
 tx_hash TEXT PRIMARY KEY, market TEXT NOT NULL, first_seq INTEGER NOT NULL,last_seq INTEGER NOT NULL,
 root TEXT NOT NULL, nonce INTEGER NOT NULL, raw TEXT NOT NULL, ceiling TEXT NOT NULL, created INTEGER NOT NULL,
 state TEXT NOT NULL, block_number INTEGER,block_hash TEXT, fee TEXT, mined_at INTEGER,
 chain_id INTEGER NOT NULL, contract TEXT NOT NULL, background INTEGER NOT NULL DEFAULT 1);
 CREATE INDEX IF NOT EXISTS tape_tx_pending ON tape_tx_journal(chain_id,contract,state);
 CREATE TABLE IF NOT EXISTS tape_worker_binding(id INTEGER PRIMARY KEY CHECK(id=1),
 chain_id INTEGER NOT NULL,contract TEXT NOT NULL,genesis TEXT NOT NULL,recorder TEXT NOT NULL);
 """


class Worker:
    def __init__(self, cfg, db, rpc):
        self.c, self.db, self.rpc = cfg, db, rpc
        self.domain = cfg.chain,cfg.contract
        self.genesis_hash = None

    def status(self, status):
        now = int(time.time())
        with self.db:
            self.db.execute('UPDATE tape_config SET status=?,heartbeat_at=? WHERE id=1 AND chain_id=? AND contract=? '
                            'AND (status!=? OR heartbeat_at<=?)',(status,now,*self.domain,status,now-15))

    def heartbeat(self):
        now = int(time.time())
        with self.db:
            self.db.execute('UPDATE tape_config SET heartbeat_at=? WHERE id=1 AND chain_id=? AND contract=? '
                            'AND heartbeat_at<=?',(now,*self.domain,now-15))

    def bind(self):
        c = self.c
        fixed(c.contract,20); fixed(c.recorder,20)
        require(c.contract != ZERO_ADDRESS and c.recorder != ZERO_ADDRESS, 'zero deployment address')
        require(int(self.rpc('eth_chainId'),16) == c.chain,'wrong RPC chain')
        genesis = self.rpc('eth_getBlockByNumber','0x0',False)['hash'].lower()
        fixed(genesis,32)
        self.genesis_hash = genesis
        if c.genesis:
            # Public full nodes prune old state, so this archive check is best effort. When an
            # endpoint still serves the deployment block, its code must match. The checks of the
            # latest runtime and immutable recorder below always run.
            try:
                deployed = self.rpc('eth_getCode',c.contract,hex(c.genesis))
            except RpcError:
                print('anchor: deployment-block state is pruned on every endpoint; checking latest code only',flush=True)
            else:
                require(deployed.lower()==runtime(c.recorder),'contract mismatch at configured deployment block')
        require(self.rpc('eth_getCode',c.contract,'latest').lower()==runtime(c.recorder),
                'runtime bytecode or immutable recorder differs from compiled TradeTape')
        who = self.rpc('eth_call',{'to':c.contract,'data':'0xf33930d9'},'latest')
        require(who.lower() == hx(fixed(c.recorder,20).rjust(32,b'\0')),'wrong contract recorder')
        require(c.keystore and c.password,'missing encrypted signer configuration')
        require(cast('wallet','address','--keystore',c.keystore,'--password-file',c.password).lower()==c.recorder,
                'encrypted signer does not match recorder')
        self.db.executescript(JOURNAL)
        with self.db:
            if 'background' not in {r[1] for r in self.db.execute('PRAGMA table_info(tape_tx_journal)')}:
                self.db.execute('ALTER TABLE tape_tx_journal ADD COLUMN background INTEGER NOT NULL DEFAULT 1')
            self.db.execute('INSERT OR IGNORE INTO tape_worker_binding VALUES(1,?,?,?,?)',
                            (*self.domain,genesis,c.recorder))
            actual = self.db.execute('SELECT chain_id,contract,genesis,recorder FROM tape_worker_binding WHERE id=1').fetchone()
            require(tuple(actual) == (*self.domain,genesis,c.recorder),'restore matching chain and ledger')
            cfg = self.db.execute('SELECT chain_id,contract FROM tape_config WHERE id=1').fetchone()
            require(cfg and (tuple(cfg)==(None,None) or tuple(cfg)==self.domain), 'engine deployment already bound')
            self.db.execute("UPDATE tape_config SET chain_id=?,contract=?,status='offline',heartbeat_at=? WHERE id=1",
                            (*self.domain,int(time.time())))

    def source(self, market, first, count=50):
        return list(self.db.execute('SELECT * FROM tape_fills WHERE chain_id=? AND contract=? AND market_id=? AND seq>=? '
                                    'ORDER BY seq LIMIT ?',(*self.domain,market,first,count)))

    def sequence(self, market):
        return int(self.rpc('eth_call',{'to':self.c.contract,'data':'0x50367b77'+fixed(market,32).hex()},'latest'),16)

    def canonical(self, block_number, block_hash):
        block = self.rpc('eth_getBlockByNumber',hex(block_number),False)
        if not block:
            # An endpoint behind the checkpoint proves nothing about a reorganisation.
            raise RpcError('RPC endpoint is behind the last checkpoint')
        return block['hash'].lower() == block_hash

    def rewind(self):
        # A surviving descendant block commits to all its ancestors. Inspect older checkpoints
        # only when the newest canonical checkpoint has moved.
        for row in self.db.execute("SELECT * FROM tape_tx_journal WHERE chain_id=? AND contract=? AND state IN ('confirmed','reverted') "
                                   "ORDER BY block_number DESC,nonce DESC",self.domain):
            checkpoint = row['block_number'],row['block_hash']
            if self.canonical(*checkpoint):
                break
            with self.db:
                self.db.execute('DELETE FROM tape_batches WHERE chain_id=? AND contract=? AND tx_hash=?',
                                (*self.domain,row['tx_hash']))
                self.db.execute("UPDATE tape_tx_journal SET state='pending',block_number=NULL,block_hash=NULL,fee=NULL,"
                                'mined_at=NULL WHERE tx_hash=?',(row['tx_hash'],))

    def pending(self,row):
        tx = row['tx_hash']
        receipt = self.rpc('eth_getTransactionReceipt',tx)
        if not receipt:
            if self.rpc('eth_getTransactionByHash',tx):
                return
            # The transaction might have been stored just before shutdown, or dropped
            # following a reorg. Check today's limits again before any retransmission.
            count, reserved = self.budget()
            if count > self.c.tx_cap or reserved > self.c.cap:
                self.status('cap_reached')
                return
            if row['background']:
                auto_count,auto_reserved=self.budget(background=True)
                if auto_count>self.c.auto_tx_cap or auto_reserved>self.c.auto_cap:
                    self.status('cap_reached')
                    return
            if int(self.rpc('eth_getBalance',self.c.recorder,'latest'),16) - int(row['ceiling']) < self.c.minimum:
                self.status('gas_low')
                return
            latest_nonce = int(self.rpc('eth_getTransactionCount',self.c.recorder,'latest'),16)
            require(latest_nonce <= row['nonce'],'recorder nonce consumed by a different transaction')
            returned = self.rpc('eth_sendRawTransaction',row['raw'])
            require(returned.lower()==tx,'RPC returned a different transaction hash')
            return
        number = int(receipt['blockNumber'],16)
        block = self.rpc('eth_getBlockByNumber',hex(number),False)
        if not block or block['hash'].lower()!=receipt['blockHash'].lower():
            return
        tip = int(self.rpc('eth_blockNumber'),16)
        if tip-number+1 < self.c.confirmations:
            return
        require(receipt['transactionHash'].lower()==tx and receipt['from'].lower()==self.c.recorder,'receipt identity differs')
        fee = int(receipt['gasUsed'],16) * int(receipt['effectiveGasPrice'],16)
        require(fee<=int(row['ceiling']),'fee exceeds reserved maximum')
        ok = int(receipt['status'],16)==1
        with self.db:
            if ok:
                batch = Batch(self.source(row['market'],row['first_seq'],row['last_seq']-row['first_seq']+1))
                require((batch.first,batch.last,batch.root)==(row['first_seq'],row['last_seq'],row['root']),'outbox changed')
                batch.verify_receipt(receipt,self.c.contract)
                self.db.execute('INSERT INTO tape_batches(market_id,first_seq,last_seq,tx_hash,block_number,root,chain_id,contract)'
                                ' VALUES(?,?,?,?,?,?,?,?)',(batch.market,batch.first,batch.last,tx,number,batch.root,*self.domain))
            self.db.execute('UPDATE tape_tx_journal SET state=?,block_number=?,block_hash=?,fee=?,mined_at=? WHERE tx_hash=?',
                            ('confirmed' if ok else 'reverted',number,block['hash'].lower(),str(fee),int(block['timestamp'],16),tx))
        require(ok,'mined execution reverted; investigate before retrying')

    def budget(self, background=False):
        midnight = int(time.time())//86400*86400
        rows = list(self.db.execute("SELECT ceiling,fee FROM tape_tx_journal WHERE chain_id=? AND contract=? "
                     "AND (?=0 OR background=1) AND (state='pending' OR created>=? OR mined_at>=?)",
                     (*self.domain,int(background),midnight,midnight)))
        return len(rows),sum(int(r['ceiling'] if r['fee'] is None else r['fee']) for r in rows)

    def next_rows(self, flush, allow_background):
        # A participant may be behind older automatic fills in this same market. Advancing
        # its contiguous prefix preserves the sequence and eventually reaches that execution.
        groups = self.db.execute("SELECT f.market_id,min(f.seq) AS first,min(f.created_at) AS oldest,count(*) AS count, "
             "max(CASE WHEN f.signer!=? THEN 2 WHEN f.source!='practice_automated' THEN 1 ELSE 0 END) AS priority "
             'FROM tape_fills f LEFT JOIN (SELECT market_id,max(last_seq) last_seq,max(block_number) prior_block FROM tape_batches '
             'WHERE chain_id=? AND contract=? GROUP BY market_id) b ON b.market_id=f.market_id '
             'WHERE f.chain_id=? AND f.contract=? AND f.seq>coalesce(b.last_seq,0) GROUP BY f.market_id '
             'ORDER BY priority DESC,coalesce(b.prior_block,0),oldest,f.market_id', (ZERO_ADDRESS,*self.domain,*self.domain))
        now = int(time.time())
        for group in groups:
            background = group['priority']==0
            if background and not allow_background:
                continue
            if not flush and group['count'] < 50 and now-group['oldest'] < 30:
                continue
            first = group['first']
            require(self.sequence(group['market_id'])+1 == first,'chain/outbox sequence differs; refusing a duplicate or gap')
            yield self.source(group['market_id'],first),background

    def fit(self, rows, price, allowance):
        # Try the complete prefix first. When it is too expensive, search for a
        # smaller prefix; the one-fill case is always tried before giving up.
        low, high = 1, len(rows)
        size, best = high, None
        while low <= high:
            batch = Batch(rows[:size])
            tx = {'from':self.c.recorder,'to':self.c.contract,'data':batch.calldata}
            gas = (int(self.rpc('eth_estimateGas',tx),16)*120 + 99)//100
            if gas*price <= allowance:
                best = batch,gas
                low = size + 1
            else:
                high = size - 1
            size = (low+high)//2
        return best

    def step(self, flush=False):
        c=self.c
        require(int(self.rpc('eth_chainId'),16)==c.chain and
                self.rpc('eth_getBlockByNumber','0x0',False)['hash'].lower() == self.genesis_hash,
                'RPC changed chains')
        self.heartbeat()
        self.rewind()
        row=self.db.execute("SELECT * FROM tape_tx_journal WHERE chain_id=? AND contract=? AND state='pending' ORDER BY nonce LIMIT 1",
                            self.domain).fetchone()
        if row:
            self.pending(row)
            return
        failures=self.db.execute("SELECT 1 FROM tape_tx_journal WHERE chain_id=? AND contract=? AND state='reverted' LIMIT 1",
                                 self.domain).fetchone()
        require(not failures,'reverted batch requires operator review')
        balance=int(self.rpc('eth_getBalance',c.recorder,'latest'),16)
        count,spent=self.budget()
        if balance <= c.minimum:
            self.status('gas_low'); return
        if count >= c.tx_cap or spent >= c.cap:
            self.status('cap_reached'); return
        auto_count,auto_spent=self.budget(background=True)
        count_room = auto_count<c.auto_tx_cap and auto_spent<c.auto_cap
        price = None
        blocked = 'ready'
        for rows,background in self.next_rows(flush,count_room):
            if price is None:
                price = int(self.rpc('eth_gasPrice'),16)
                require(price>0,'RPC returned zero gas price')
            fee_room = c.cap - spent
            if background:
                fee_room = min(fee_room,c.auto_cap-auto_spent)
            allowance = min(fee_room,balance-c.minimum)
            found = self.fit(rows,price,allowance)
            if found:
                batch,gas = found
                ceiling = gas*price
                break
            if not background:
                blocked = 'gas_low' if balance-c.minimum < fee_room else 'cap_reached'
        else:
            self.status(blocked)
            return
        self.status('ready')
        nonce=int(self.rpc('eth_getTransactionCount',c.recorder,'pending'),16)
        require(int(self.rpc('eth_getTransactionCount',c.recorder,'latest'),16)==nonce,'recorder has external pending transactions')
        raw=cast('mktx',c.contract,batch.calldata,'--from',c.recorder,'--legacy','--chain',str(c.chain),
                 '--nonce',str(nonce),'--gas-price',str(price),'--gas-limit',str(gas),'--value','0',
                 '--keystore',c.keystore,'--password-file',c.password,env={**os.environ,'ETH_RPC_URL':self.rpc.url})
        tx_hash=hx(keccak(bytes.fromhex(raw.removeprefix('0x'))))
        # Stage signed bytes durably before any broadcast. Retries publish the same nonce and hash.
        with self.db:
            self.db.execute("INSERT INTO tape_tx_journal(tx_hash,market,first_seq,last_seq,root,nonce,raw,ceiling,created,state,"
                            "chain_id,contract,background) VALUES(?,?,?,?,?,?,?,?,?,'pending',?,?,?)",
                            (tx_hash,batch.market,batch.first,batch.last,batch.root,nonce,raw,str(ceiling),int(time.time()),
                             *self.domain,int(background)))
        pending = self.db.execute('SELECT * FROM tape_tx_journal WHERE tx_hash=?',(tx_hash,)).fetchone()
        self.pending(pending)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode',choices=('run','local'))
    parser.add_argument('--once',action='store_true',help='perform a single reconciliation step')
    parser.add_argument('--flush',action='store_true',help='flush a partially filled batch immediately')
    args=parser.parse_args()
    os.umask(0o077)
    cfg=Settings()
    rpc=RPC(os.getenv('TAPE_RPC_URLS') or os.environ['TAPE_RPC_URL'])
    cfg.folder.mkdir(mode=0o700,parents=True,exist_ok=True)
    with cfg.db.with_name(cfg.db.name + '.tape.lock').open('a') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX | fcntl.LOCK_NB)
        # An existing initialized engine DB is mandatory; a typo must not create another database.
        with contextlib.closing(sqlite3.connect(cfg.db.as_uri()+'?mode=rw',uri=True,timeout=15)) as db:
            db.row_factory=sqlite3.Row
            db.execute('PRAGMA busy_timeout=15000')
            db.execute('PRAGMA synchronous=FULL')
            if args.mode=='local':
                init_local(rpc,cfg,db)
            w=Worker(cfg,db,rpc)
            stopping=False
            def stop(_signum,_frame):
                nonlocal stopping
                stopping=True
            signal.signal(signal.SIGTERM,stop)
            signal.signal(signal.SIGINT,stop)
            # An unreachable RPC is temporary: keep the status honest and retry with backoff.
            # An identity mismatch (ValueError) still stops the worker for operator review.
            delay=cfg.period
            while True:
                try:
                    w.bind()
                    break
                except RpcError as error:
                    w.status('offline')
                    print(f'anchor: binding deferred: {error}',flush=True)
                    if args.once or stopping:
                        return 1
                    time.sleep(delay)
                    delay=min(delay*2,120)
                except ValueError:
                    w.status('offline')
                    raise
            while not stopping:
                try:
                    w.step(args.flush)
                except (ValueError,RpcError,sqlite3.Error) as error:
                    w.status('offline' if isinstance(error,RpcError) else 'paused')
                    print(f'anchor: {str(error)}',flush=True)
                    if args.once or not isinstance(error,RpcError):
                        return 1
                if args.once:
                    return 0
                time.sleep(cfg.period)
            w.status('offline')
            return 0


if __name__=='__main__':
    raise SystemExit(main())
