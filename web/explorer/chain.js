import {hashBytes, isAddress, isHash, leafHash, verifyReceipt} from '../assets/proof.js';

// The hosted explorer reads Arbitrum Sepolia. A Docker checkout running the chain profile
// switches to its own Anvil node (chain 31337) once the local engine reports that deployment.
export const SEPOLIA = Object.freeze({
  chain:421614, name:'Arbitrum Sepolia', local:false, scan:'https://sepolia.arbiscan.io',
  tape:'0xD700880dC7B159a81C7B0f081dF7660b6E5c7370',
  registry:'0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F',
  recorder:'0xa14f2f5Cf10AaB2AeC16CEA201f35FF83bcb6e0B',
  deployment:335826009
});
export const dailyBudget = 29_000_000_000_000n;
export const reserve = 15_000_000_000_000n;
export const net = {...SEPOLIA};
let nodes = [
  {url:'https://sepolia-rollup.arbitrum.io/rpc', span:1_000_000},
  {url:'https://arbitrum-sepolia-rpc.publicnode.com', span:48_000},
  {url:'https://arbitrum-sepolia.drpc.org', span:100}
];
export function useLocal(contract) {
  requireValue(isAddress(contract),'Invalid local contract.');
  Object.assign(net,{chain:31337, name:'Local Anvil', local:true, scan:null, tape:contract, registry:null, recorder:null, deployment:0});
  nodes = [{url:`${location.protocol}//${location.hostname}:8545`, span:100_000}];
  observed.clear();
  cursor = null;
}
const topic = signature => hashBytes(new TextEncoder().encode(signature));
const fillTopic = topic('Fill(bytes32,uint64,bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)');
const batchTopic = topic('Batch(bytes32,uint64,uint64,bytes32)');
const settlementTopic = topic('ReceiptRecorded(bytes32,uint8,bytes32,bytes32,bytes32,uint64)');
const hex = value => '0x'+value.toString(16);
const equal = (a,b) => typeof a === 'string' && typeof b === 'string' && a.toLowerCase() === b.toLowerCase();
const requireValue = (test, message) => { if (!test) throw new Error(message); };
const quantity = value => {
  requireValue(typeof value === 'string' && /^0x[0-9a-f]+$/i.test(value),'Invalid RPC quantity.');
  return BigInt(value);
};
let callId = 0;
async function request(node, method, params) {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), 5000);
  try {
    const id = ++callId;
    const response = await fetch(node.url, {method:'POST', headers:{'Content-Type':'application/json'},
      body:JSON.stringify({jsonrpc:'2.0',id,method,params}), signal:abort.signal, credentials:'omit',
      cache:'no-store', referrerPolicy:'no-referrer'});
    if (!response.ok) throw new Error('RPC temporarily unavailable.');
    const result = await response.json();
    requireValue(result.id === id && !result.error && result.result != null, 'RPC returned no matching result.');
    return result.result;
  } finally { clearTimeout(timer); }
}
async function withNode(read) {
  for (const node of nodes) {
    if (node.failedUntil > Date.now()) continue;
    try {
      if (!node.pinned) {
        node.pinned = request(node,'eth_chainId',[]).then(result => {
          requireValue(quantity(result) === BigInt(net.chain), 'RPC network mismatch.');
        });
      }
      await node.pinned;
      return await read(node);
    } catch {
      node.pinned = null;
      node.failedUntil = Date.now()+6000;
    }
  }
  throw new Error(net.local ? 'Local Anvil node unavailable on port 8545.' : 'Public Arbitrum RPCs unavailable. Retry shortly.');
}
const rpc = (method,params) => withNode(node => request(node,method,params));
const recorderCall = topic('recorder()').slice(0,10);
export async function network() {
  if (!net.recorder) {
    const word = await rpc('eth_call',[{to:net.tape,data:recorderCall},'latest']);
    requireValue(/^0x0{24}[0-9a-f]{40}$/i.test(word),'Invalid recorder address.');
    net.recorder = '0x'+word.slice(-40);
  }
  const [head,gas,balance] = await Promise.all([rpc('eth_blockNumber',[]), rpc('eth_gasPrice',[]), rpc('eth_getBalance',[net.recorder,'latest'])]);
  return {head:Number(quantity(head)),gas:quantity(gas),balance:quantity(balance)};
}
function decode(log) {
  if (log.removed || !isHash(log.blockHash) || !isHash(log.transactionHash) || !isHash(log.topics?.[1])) return null;
  const [event,marketId,seq,fillId] = log.topics;
  const fields = log.data?.slice(2).match(/[0-9a-f]{64}/gi)?.map(v=>'0x'+v) || [];
  const base = {marketId,block:Number(quantity(log.blockNumber)),blockHash:log.blockHash,tx:log.transactionHash,idx:Number(quantity(log.logIndex))};
  if (equal(log.address,net.tape)) {
    if (event === batchTopic && fields.length === 3) return {...base,kind:'batch', first:quantity(fields[0]).toString(), last:quantity(fields[1]).toString(), root:fields[2]};
    if (event === fillTopic && fields.length === 8 && isHash(seq) && isHash(fillId)) return {...base,kind:'fill',fillId,
      seq:quantity(seq).toString(),outcome:Number(quantity(fields[0])),side:Number(quantity(fields[1])),price:Number(quantity(fields[2])),
      shares:quantity(fields[3]).toString(),makerTag:fields[4],takerTag:fields[5],signer:'0x'+fields[6].slice(-40),orderDigest:fields[7]};
  }
  if (net.registry && equal(log.address,net.registry) && event === settlementTopic && fields.length === 5) return {...base,kind:'settlement',
    outcome:Number(quantity(fields[0])),zone:fields[1],perimeter:fields[2],evidence:fields[3],at:Number(quantity(fields[4]))};
  return null;
}
const observed = new Map();
let cursor = null;
async function blockAt(height) {
  return withNode(async node => {
    const block = await request(node,'eth_getBlockByNumber',[hex(height),false]);
    requireValue(isHash(block.hash) && Number(quantity(block.number))===height, 'Block height mismatch.');
    return block;
  });
}
export async function history(head) {
  // Keep a three-block confirmation margin and check the last scanned block on each refresh.
  const end = net.local ? head : head-3;
  requireValue(end>=net.deployment && (!cursor || end>=cursor.height),'The RPC head is behind the last check.');
  if (cursor && !equal((await blockAt(cursor.height)).hash,cursor.hash)) {
    cursor = null;
    observed.clear();
  }
  let start = cursor ? cursor.height+1 : net.deployment;
  if (start<=end) {
    const checkpoint = await blockAt(end);
    const pending = [];
    while (start<=end) {
      const {logs,through} = await withNode(async node => {
        const through = Math.min(end,start+node.span-1);
        const ranges = await Promise.all([net.tape,net.registry].filter(Boolean).map(address => request(node,'eth_getLogs',[{
          address,fromBlock:hex(start),toBlock:hex(through)
        }])));
        requireValue(ranges.every(Array.isArray),'Invalid RPC log response.');
        return {logs:ranges.flat(),through};
      });
      pending.push(...logs.map(decode).filter(Boolean));
      start=through+1;
    }
    requireValue(equal((await blockAt(end)).hash,checkpoint.hash), 'The chain changed during the scan. Refresh to retry.');
    for (const entry of pending) observed.set(entry.tx+':'+entry.idx,entry);
    cursor = {height:end,hash:checkpoint.hash};
  }
  return Array.from(observed.values()).sort((a,b)=>b.block-a.block || b.idx-a.idx);
}
export async function receipt(tx,blockHash) {
  requireValue(isHash(tx) && isHash(blockHash),'Invalid transaction reference.');
  return withNode(async node => {
    const r = await request(node,'eth_getTransactionReceipt',[tx]);
    requireValue(equal(r.transactionHash,tx) && equal(r.blockHash,blockHash) && quantity(r.status)===1n && equal(r.to,net.tape),
      'Confirmed transaction changed. Refresh the feed.');
    return r;
  });
}
const costs = new Map(), times = new Map();
export async function batchCost(batch) {
  const key = batch.tx+batch.blockHash;
  if (!costs.has(key)) {
    const r = await receipt(batch.tx,batch.blockHash);
    costs.set(key,quantity(r.gasUsed)*quantity(r.effectiveGasPrice));
  }
  return costs.get(key);
}
export async function batchTime(batch) {
  if (!times.has(batch.blockHash)) {
    const block = await blockAt(batch.block);
    requireValue(equal(block.hash,batch.blockHash),'Batch block changed.');
    times.set(batch.blockHash, Number(quantity(block.timestamp)));
  }
  return times.get(batch.blockHash);
}
function proofFor(events,index) {
  let layer=events.map(leafHash);
  const leaf=layer[index], path=[];
  while(layer.length>1) {
    path.push(layer[index^1] || layer[index]);
    const next=[];
    for(let i=0;i<layer.length;i+=2) {
      const ordered=[layer[i].slice(2),(layer[i+1] || layer[i]).slice(2)].sort().join('');
      next.push(hashBytes(Uint8Array.from(ordered.match(/../g),pair=>parseInt(pair,16))));
    }
    index=Math.floor(index/2);
    layer=next;
  }
  return {leaf,proof:path,root:layer[0]};
}
export async function verify(batch, fillId, detail) {
  const r = await receipt(batch.tx,batch.blockHash);
  const all = r.logs.map(decode).filter(e=>e?.marketId===batch.marketId);
  const match = all.filter(e=>e.kind==='batch' && e.root===batch.root && e.first===batch.first && e.last===batch.last);
  const fills = all.filter(e=>e.kind==='fill').sort((a,b)=>a.idx-b.idx);
  requireValue(match.length===1 && fills.length>0 && fills.length<=50 && fills.every((f,i)=>BigInt(f.seq)===BigInt(batch.first)+BigInt(i))
    && fills.at(-1).seq===batch.last, 'The batch sequence does not match its receipt.');
  const index=fillId ? fills.findIndex(e=>equal(e.fillId,fillId)) : 0;
  requireValue(index>=0,'Fill missing from chain receipt.');
  const derived=proofFor(fills,index);
  requireValue(equal(derived.root,batch.root),'The recomputed Merkle root differs from the chain.');
  if (detail) {
    requireValue(equal(detail.fill?.fillId,fillId) && equal(detail.config?.contract,net.tape)
      && equal(detail.fill?.anchor?.txHash,batch.tx), 'The engine proof identifies a different fill or deployment.');
    verifyReceipt(detail,r,net.chain);
  }
  return {...derived,count:fills.length};
}
