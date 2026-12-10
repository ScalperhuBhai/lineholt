"""Offline journal and wire regressions. Uses cast for independent Keccak and ABI checks."""
from pathlib import Path
import sqlite3
import tempfile
import time
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from anchor import RPC, Batch, JOURNAL, RpcError, Worker, cast, contract_address, init_local
from wire import ZERO_ADDRESS, hx, keccak, runtime, u


def word(i):
    return hx(u(i))


class MockRPC:
    url='local-test'
    def __init__(self):
        self.receipt=None
        self.sent=[]
        self.chain_seq=0
        self.canonical=word(12)
        self.balance=10**18
        self.height=32
    def __call__(self, method,*params):
        if method=='eth_chainId': return hex(31337)
        if method=='eth_getBlockByNumber':
            return {'hash':word(1) if params[0]=='0x0' else self.canonical,'timestamp':hex(int(time.time()))}
        if method=='eth_getBalance': return hex(self.balance)
        if method=='eth_call': return word(self.chain_seq)
        if method=='eth_getTransactionByHash': return None
        if method=='eth_getTransactionReceipt': return self.receipt
        if method=='eth_getTransactionCount': return '0x0'
        if method=='eth_gasPrice': return hex(10)
        if method=='eth_estimateGas': return hex(100_000)
        if method=='eth_blockNumber': return hex(self.height)
        if method=='eth_sendRawTransaction':
            self.sent.append(params[0])
            return hx(keccak(bytes.fromhex(params[0][2:])))
        raise AssertionError(method)


class Pipeline(unittest.TestCase):
    def setUp(self):
        self.db=sqlite3.connect(':memory:')
        self.db.row_factory=sqlite3.Row
        self.addCleanup(self.db.close)
        self.rpc=MockRPC()
        self.c=SimpleNamespace(chain=31337,contract='0x'+'a1'*20,recorder='0x'+'b2'*20,
            confirmations=2,minimum=100,cap=10**16,tx_cap=15,auto_cap=10**15,auto_tx_cap=3,keystore='unused',password='unused')
        self.db.executescript(JOURNAL + """
          CREATE TABLE tape_fills(chain_id,contract,market_id,seq,fill_id,outcome,side,price,shares,
                                 maker_tag,taker_tag,signer,order_digest,created_at,source);
          CREATE TABLE tape_config(id,chain_id,contract,status,heartbeat_at INTEGER DEFAULT 0);
          CREATE TABLE tape_batches(market_id,first_seq,last_seq,tx_hash,block_number,root,chain_id,contract,
                                   PRIMARY KEY(chain_id,contract,market_id,first_seq));
        """)
        self.db.execute('INSERT INTO tape_config(id,chain_id,contract,status) VALUES(1,?,?,?)',(self.c.chain,self.c.contract,'offline'))
        self.w=Worker(self.c,self.db,self.rpc)
        self.w.genesis_hash=word(1)
        self.m=word(123)
        self.rows(0,ZERO_ADDRESS,1)
        self.rows(self.c.chain,self.c.contract,3)
    def rows(self, chain, contract, n):
        for i in range(1,n+1):
            self.db.execute('INSERT INTO tape_fills VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
                 (chain,contract,self.m,i,word(i),0,0,51,2,word(8),word(9),ZERO_ADDRESS,word(0),int(time.time()),'private_seed'))
        self.db.commit()
    def status(self):
        return self.db.execute('SELECT status FROM tape_config').fetchone()[0]
    def queue(self):
        with patch('anchor.cast',return_value='0x02123a'):
            self.w.step(flush=True)
        return self.db.execute('SELECT * FROM tape_tx_journal').fetchone()
    def mined(self, row):
        b=Batch(self.w.source(self.m,1))
        self.rpc.chain_seq=3
        self.rpc.receipt={'from':self.c.recorder,'to':self.c.contract,'transactionHash':row['tx_hash'],
             'status':'0x1','gasUsed':'0x20','effectiveGasPrice':'0xa','blockNumber':'0x1e','blockHash':self.rpc.canonical,
             'logs':[{'address':self.c.contract,'topics':topics,'data':data} for topics,data in b.events]}
    def test_flat_abi_matches_foundry_and_odd_merkle(self):
        batch=Batch(self.w.source(self.m,1))
        fields=lambda i:f'({word(i)},0,0,51,2,{word(8)},{word(9)},{ZERO_ADDRESS},{word(0)})'
        expected=cast('calldata','recordBatch(bytes32,uint64,(bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)[])',
                      self.m,'1','['+','.join(fields(i) for i in (1,2,3))+']')
        self.assertEqual(batch.calldata,expected)
        leaves=[]
        for i in range(1,4):
            abi=cast('abi-encode','f(bytes32,uint64,bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)',
                     self.m,i,word(i),0,0,51,2,word(8),word(9),ZERO_ADDRESS,word(0))
            leaves.append(keccak(bytes.fromhex(abi[2:])))
        pair=lambda a,b: keccak(b''.join(sorted([a,b])))
        self.assertEqual(batch.root,hx(pair(pair(*leaves[:2]),pair(leaves[2],leaves[2]))))
    def test_persisted_retry_reorg_and_event_verification(self):
        row=self.queue()
        self.assertEqual(len(self.rpc.sent),1)
        self.assertEqual(row['last_seq'],3)
        self.w.step()
        self.assertEqual(self.rpc.sent[0],self.rpc.sent[1])
        self.mined(row)
        self.rpc.height=30
        self.w.step()
        self.assertEqual(self.db.execute('SELECT count(*) FROM tape_batches').fetchone()[0],0)
        self.rpc.height=31
        self.rpc.receipt['logs'][0]['data']=word(0)
        with self.assertRaisesRegex(ValueError,'event fields'): self.w.step()
        self.mined(row)
        self.w.step()
        self.assertEqual(self.w.budget(),(1,320))
        self.rpc.canonical=word(13); self.rpc.receipt=None; self.rpc.chain_seq=0
        self.w.step()
        self.assertEqual(self.rpc.sent[-1],row['raw'])
        self.assertEqual(self.db.execute('SELECT count(*) FROM tape_batches').fetchone()[0],0)
        self.mined(row); self.w.step()
        self.assertEqual(self.db.execute('SELECT count(*) FROM tape_batches').fetchone()[0],1)
    def test_age_budget_and_low_balance(self):
        self.w.step()
        self.assertEqual(len(self.rpc.sent),0)
        self.rpc.balance=10
        self.w.step(flush=True)
        self.assertEqual(self.status(),'gas_low')
        self.rpc.balance=10**18; self.c.cap=1_199_999
        self.w.step(flush=True)
        self.assertEqual(self.status(),'cap_reached')
        self.c.cap=2_000_000; self.c.tx_cap=1
        row=self.queue(); self.mined(row); self.w.step(); self.w.step()
        self.assertEqual(self.status(),'cap_reached')
    def test_outbox_gap_and_chain_drift(self):
        self.db.execute('DELETE FROM tape_fills WHERE seq=2')
        with self.assertRaisesRegex(ValueError,'sequence gap'): self.w.step(flush=True)
        self.w.genesis_hash=word(2)
        with self.assertRaisesRegex(ValueError,'changed chains'): self.w.step(flush=True)
    def test_priority_and_background_reserve(self):
        original=self.m
        self.db.execute("UPDATE tape_fills SET source='practice_automated',created_at=0")
        self.assertEqual(list(self.w.next_rows(True,False)),[])
        self.m=word(124); self.rows(self.c.chain,self.c.contract,1)
        self.m=word(125); self.rows(self.c.chain,self.c.contract,1)
        self.db.execute('UPDATE tape_fills SET signer=?,order_digest=? WHERE market_id=?',(self.c.recorder,word(33),self.m))
        rows,auto=next(self.w.next_rows(True,True))
        self.assertFalse(auto); self.assertEqual(rows[0]['market_id'],self.m)
        self.db.execute('DELETE FROM tape_fills WHERE market_id != ?', (original,))
        self.c.auto_tx_cap=0; self.w.step(flush=True)
        self.assertEqual(self.status(),'ready'); self.assertEqual(self.rpc.sent,[])
    def test_batch_shrinks_under_fee_budget(self):
        original=self.w.rpc
        def metered(method,*args):
            if method=='eth_estimateGas':
                data=bytes.fromhex(args[0]['data'][2:])
                count=int.from_bytes(data[4+3*32:4+4*32],'big')
                return hex(1000+count*100)
            return original(method,*args)
        self.w.rpc=metered
        rows=self.w.source(self.m,1)
        size,gas=self.w.fit(rows,1,1440)
        self.assertEqual((size.first,size.last,gas),(1,2,1440))
        self.assertIsNone(self.w.fit(rows,1,1319))

    def test_local_encrypted_signer_survives_restart_without_refunding(self):
        with tempfile.TemporaryDirectory() as folder:
            cfg=SimpleNamespace(folder=Path(folder),chain=31337)
            self.db.execute('UPDATE tape_config SET chain_id=NULL,contract=NULL')
            sender=self.c.recorder
            destination=contract_address(sender,0)
            fixture={'code':'0x','funds':0,'deploys':0}
            def local(method,*args):
                if method=='web3_clientVersion': return 'anvil/offline-fixture'
                if method=='eth_accounts': return [sender]
                if method=='eth_getCode': return fixture['code']
                if method=='eth_sendTransaction':
                    fixture['deploys']+=1
                    fixture['code']=runtime('0x'+args[0]['data'][-40:])
                    return word(11)
                if method=='eth_getTransactionReceipt': return {'status':'0x1','contractAddress':destination}
                if method=='anvil_setBalance':
                    fixture['funds']+=1
                    return True
                return self.rpc(method,*args)
            init_local(local,cfg,self.db)
            self.assertNotEqual(cfg.recorder,ZERO_ADDRESS)
            self.db.execute('UPDATE tape_config SET chain_id=31337,contract=?',(cfg.contract,))
            init_local(local,cfg,self.db)
            self.assertEqual((fixture['deploys'],fixture['funds']),(1,1))

    def test_rpc_failover_sticks_to_the_endpoint_that_answered(self):
        calls=[]
        def once(_self,url,method,params):
            calls.append(url)
            if url=='https://primary.invalid': raise RpcError(method+' RPC error -32000')
            return '0x1'
        with patch.object(RPC,'once',once):
            rpc=RPC('https://primary.invalid, https://fallback.invalid')
            self.assertEqual(rpc('eth_blockNumber'),'0x1')
            self.assertEqual(rpc.url,'https://fallback.invalid')
            self.assertEqual(rpc('eth_blockNumber'),'0x1')
        self.assertEqual(calls,['https://primary.invalid','https://fallback.invalid','https://fallback.invalid'])
        with patch.object(RPC,'once',lambda *_: (_ for _ in ()).throw(RpcError('down'))):
            with self.assertRaisesRegex(RpcError,'down'): RPC(['https://a.invalid','https://b.invalid'])('eth_chainId')

    def bind_with(self, archive):
        self.c.genesis=5
        code=runtime(self.c.recorder)
        def chain(method,*params):
            if method=='eth_getCode':
                if params[1]=='latest': return code
                return archive(params)
            if method=='eth_call': return hx(bytes.fromhex(self.c.recorder[2:]).rjust(32,b'\0'))
            return self.rpc(method,*params)
        self.w.rpc=chain
        with patch('anchor.cast',return_value=self.c.recorder):
            self.w.bind()

    def test_bind_accepts_pruned_deployment_state_but_not_a_mismatch(self):
        def pruned(_):
            raise RpcError('eth_getCode RPC error -32000')
        self.bind_with(pruned)
        self.assertEqual(self.db.execute('SELECT recorder FROM tape_worker_binding').fetchone()[0],self.c.recorder)
        with self.assertRaisesRegex(ValueError,'configured deployment block'):
            self.bind_with(lambda _: '0x')

    def test_lagging_endpoint_does_not_rewind_a_checkpoint(self):
        row=self.queue(); self.mined(row); self.rpc.height=31; self.w.step()
        self.assertEqual(self.db.execute('SELECT count(*) FROM tape_batches').fetchone()[0],1)
        original=self.w.rpc
        self.w.rpc=lambda method,*params: None if method=='eth_getBlockByNumber' and params[0]!='0x0' else original(method,*params)
        with self.assertRaisesRegex(RpcError,'behind'): self.w.rewind()
        self.assertEqual(self.db.execute('SELECT count(*) FROM tape_batches').fetchone()[0],1)

    def test_runtime_and_create_address(self):
        self.assertIn(self.c.recorder[2:],runtime(self.c.recorder))
        expected=cast('compute-address',self.c.recorder,'--nonce',3).split()[-1].lower()
        self.assertEqual(contract_address(self.c.recorder,3),expected)


if __name__=='__main__':
    unittest.main()
