import {esc, cents, number, time, title} from '../views.js';
import {isAddress, isHash, verifyReceipt} from './proof.js';
import {fillOrigin} from './fill-origin.js';

export const SEPOLIA = 421614;
export const LOCAL = 31337;
const ZERO = /^0x0{40}$/i;
const explorers = 'https://sepolia.arbiscan.io';
const readNodes = ['https://sepolia-rollup.arbitrum.io/rpc','https://arbitrum-sepolia-rpc.publicnode.com','https://arbitrum-sepolia.drpc.org'];
const loopback = ['localhost','[::1]',[127,0,0,1].join('.')].includes(location.hostname);
const localNode = `${location.protocol}//${location.hostname}:8545`;
const compact = value => isHash(value) || isAddress(value) ? `${value.slice(0,8)}…${value.slice(-6)}` : '—';
export const networkName = id => Number(id)===SEPOLIA?'Arbitrum Sepolia':Number(id)===LOCAL?'Local Anvil':'Offline';
export const hasNetwork = cfg => [LOCAL,SEPOLIA].includes(Number(cfg?.chainId)) && isAddress(cfg.contract);
export const devAvailable = cfg => loopback && hasNetwork(cfg) && Number(cfg.chainId)===LOCAL;
const signed = f => isAddress(f.signer) && !ZERO.test(f.signer);
const paused = cfg => /paused|gas_low|cap_reached|low.balance|low.gas|daily.cap|budget/i.test(String(cfg?.status||''));
const txUrl = (chainId,hash) => Number(chainId)===SEPOLIA && isHash(hash) ? `${explorers}/tx/${hash}` : '';
function badge(f,cfg) {
  if(f.anchor && f.status==='confirmed')return '<span class="pill yes">Confirmed</span>';
  if(f.status==='offline'||!hasNetwork(cfg))return '<span class="pill">Local record</span>';
  const delayed=paused(cfg)||cfg.status==='disconnected';
  const text=cfg.status==='gas_low'?'Pending · low gas':cfg.status==='cap_reached'?'Pending · daily cap':cfg.status==='disconnected'?'Pending · disconnected':paused(cfg)?'Pending · paused':'Pending';
  return `<span class="pill ${delayed?'no':''}">${text}</span>`;
}
function marketName(market) {
  if(market==='featured')return 'Los Angeles wildfire';
  if(market==='mesa')return 'Mesa wildfire';
  const id=String(market||'');
  if(/^7072616374696365[a-f0-9]{8}$/i.test(id))return 'Practice · '+time(parseInt(id.slice(-8),16)*3600);
  return 'Event '+id.slice(-8);
}
function notice(cfg) {
  if(!hasNetwork(cfg))return 'Offline mode. Fills stay in this paper exchange. The optional chain profile publishes them to a local test network.';
  if(cfg.status==='disconnected')return 'Anchor worker disconnected. Paper trading continues. The last recorded chain statuses remain visible. Use Verify this fill to read a confirmed receipt from the chain.';
  if(paused(cfg)){
    const cause=String(cfg.reason||cfg.status).toLowerCase();
    const detail=/gas|balance/.test(cause)?'Testnet gas is low.':/cap|budget|limit/.test(cause)?'The daily transaction cap was reached.':'Publication will resume when the recorder is ready.';
    return `Anchoring paused. ${detail} Paper trading remains available.`;
  }
  return Number(cfg.chainId)===LOCAL?'This Docker instance batches fills on its local Anvil chain.':'The exchange batches matched paper trades on Arbitrum Sepolia (testnet).';
}
function sourceName(f) {
  const origin=fillOrigin(f);
  if(origin==='audit')return 'Audit order ↔ seed desk';
  if(origin==='release')return 'Release rehearsal ↔ seed desk';
  return ({practice_automated:'Automated desks',practice_peer:'Visitor ↔ visitor',practice_participant:'Visitor ↔ simulator',
    community_seed:'Visitor ↔ seed desk',community_peer:'Visitor ↔ visitor',private_seed:'Visitor ↔ seed desk',
    private_scenario_counterparty:'Visitor ↔ scenario desk'})[f.source]||'Paper execution';
}
function row(f,cfg) {
  if(!isHash(f.fillId))return '';
  const seq=esc(f.seq), hash=esc(f.fillId);
  return `<tr data-fill-id="${hash}" data-state="${f.anchor&&f.status==='confirmed'?'confirmed':f.status==='offline'?'offline':'pending'}">
    <td><button class="text-link" data-act="fill-detail" data-fill-id="${hash}">Fill #${seq}</button><small>${esc(marketName(f.market))}</small></td>
    <td data-label="Order">${Number(f.side)===0?'Buy':'Sell'} ${Number(f.outcome)===0?'Yes':'No'}<small>${esc(time(f.at))}</small></td>
    <td data-label="Shares × price">${number(f.shares)} × ${cents(f.price)}</td><td data-label="Authorization">${f.source==='practice_automated'?'Automated desks':signed(f)?'Wallet signed':'Paper account'}${f.source==='practice_automated'?'':`<small>${esc(sourceName(f))}</small>`}</td>
    <td>${badge(f,cfg)}</td></tr>`;
}
function fillsTable(items,cfg) {
  return `<div class="scroll-table fill-table"><table><thead><tr><th scope="col">Execution</th><th scope="col">Order</th><th scope="col">Shares × price</th><th scope="col">Authorization</th><th scope="col">Chain status</th></tr></thead><tbody>${items.map(f=>row(f,cfg)).join('')}</tbody></table></div>`;
}
export function publicTape(data) {
  const {config,fills}=data;
  const visitors=fills.filter(f=>fillOrigin(f)==='visitor');
  const practice=fills.filter(f=>fillOrigin(f)==='automated');
  const checks=fills.filter(f=>['audit','release'].includes(fillOrigin(f)));
  const contract=esc(config.contract);
  const address=!hasNetwork(config)?'':Number(config.chainId)===SEPOLIA?
    `<a class="mono" href="${explorers}/address/${contract}" target="_blank" rel="noopener noreferrer" aria-label="TradeTape contract on Arbiscan" title="${contract}">${esc(compact(contract))}</a>`:
    `<span class="mono" title="${contract}">${esc(compact(contract))}</span>`;
  return `<section data-screen="tape"><div class="heading"><div><div class="eyebrow">Public executions</div><h1>Trade tape</h1><p>${esc(notice(config))}</p></div><div class="tape-network"><b>${esc(networkName(config.chainId))}</b>${address}</div></div>
    <section class="panel visitor-fills"><div class="panel-head"><h2>Visitor fills</h2><button class="secondary" data-act="refresh-tape">Refresh</button></div>
    ${visitors.length?fillsTable(visitors,config):'<p class="empty">No visitor fills yet. <a href="#market">Place a paper trade</a></p>'}</section>
    <section class="panel automated-fills"><div class="panel-head"><h2>Automated practice fills</h2></div>
    ${practice.length?fillsTable(practice,config):'<p class="empty">No automated practice fills recorded.</p>'}</section>
    ${checks.length?`<section class="panel check-fills"><div class="panel-head"><h2>Release and audit fills</h2></div>${fillsTable(checks,config)}</section>`:''}</section>`;
}
export function personalTape(data) {
  if(!data)return '<p class="empty">Fill records unavailable. <button class="text-link" data-act="refresh-tape">Retry</button></p>';
  return `<div class="panel-head inner-head"><h2>Your recent fills</h2><a href="#tape" class="text-link">Public tape</a></div>
    ${paused(data.config)||data.config.status==='disconnected'?`<p class="empty">${esc(notice(data.config))}</p>`:''}
    ${data.fills.length?fillsTable(data.fills,data.config):'<p class="empty">No fills in this market yet.</p>'}`;
}
export function detailView({fill:f,config,proof,leaf}) {
  const a=f.anchor, confirmed=Boolean(a&&f.status==='confirmed');
  const tx=confirmed?txUrl(a.chainId,a.txHash):'';
  const facts=[
    ['Market',marketName(f.market)], ['Participants',sourceName(f)], ['Execution',`${Number(f.side)===0?'Buy':'Sell'} ${Number(f.outcome)===0?'Yes':'No'} · ${number(f.shares)} shares at ${cents(f.price)}`],
    ['Time',time(f.at)],['Fill ID',f.fillId],['Order signer',signed(f)?f.signer:'Unsigned paper order']
  ];
  facts.push(['Maker tag',f.makerTag],['Taker tag',f.takerTag]);
  if(signed(f))facts.push(['Signed order digest',f.orderDigest]);
  if(confirmed)facts.push(['Network',networkName(a.chainId)],['Block',number(a.blockNumber)],['Batch',`#${a.firstSeq}–${a.lastSeq}`],['Batch root',a.root],['Leaf',leaf],['Proof siblings',String(proof?.length??0)]);
  const txLink=tx?`<a href="${tx}" target="_blank" rel="noopener noreferrer">Open transaction on Arbiscan</a>`:'';
  const auth=[['Maker',f.makerAuth],['Taker',f.takerAuth]].filter(([,a])=>a).map(([role,auth])=>
    '<div><dt>'+role+' signed order</dt><dd>'+esc(auth.signer)+' · '+number(auth.shares)+' shares at '+cents(auth.price)+'<br>Digest '+esc(auth.digest)+'</dd></div>').join('');
  const result=confirmed?`<div class="proof-header"><div><span>Batch #${esc(a.firstSeq)}–${esc(a.lastSeq)} · ${esc(networkName(a.chainId))}</span><strong>Root ${esc(compact(a.root))}</strong></div>${txLink}</div>
    <button class="primary" data-act="verify-fill" data-fill-id="${esc(f.fillId)}">Verify this fill</button><p id="fill-proof-status" role="status">Compare the execution and its Merkle path with the chain receipt.</p>`:
    `<p>${esc(f.status==='offline'?'This fill was matched in offline mode and stays in the local database.':notice(config))}</p>${f.status==='offline'?'':`<button class="secondary" data-act="fill-detail" data-fill-id="${esc(f.fillId)}">Check status</button>`}`;
  return `<div class="fill-summary">${badge(f,config)}<b>Fill #${esc(f.seq)}</b></div>
    <p><strong>${Number(f.side)===0?'Buy':'Sell'} ${Number(f.outcome)===0?'Yes':'No'} · ${number(f.shares)} shares at ${cents(f.price)}</strong><br>${esc(marketName(f.market))} · ${esc(time(f.at))}</p>
    ${result}<details class="proof-inputs"><summary>Execution and proof inputs</summary><dl class="receipt-facts">${auth}
    ${facts.map(([label,value])=>`<div><dt>${esc(label)}</dt><dd>${esc(value)}</dd></div>`).join('')}
    ${confirmed?`<div><dt>Transaction</dt><dd>${esc(a.txHash)}</dd></div>`:''}</dl></details>`;
}

async function rpc(node,method,params) {
  const abort=new AbortController();
  const timeout=setTimeout(()=>abort.abort(),6500);
  try {
    const resp=await fetch(node,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({jsonrpc:'2.0',id:1,method,params}),signal:abort.signal,credentials:'omit',cache:'no-store',referrerPolicy:'no-referrer'});
    if(!resp.ok)throw new Error('RPC unavailable.');
    const answer=await resp.json();
    if(answer.error||answer.result==null)throw new Error('RPC returned no result.');
    return answer.result;
  }finally{clearTimeout(timeout);}
}
export async function checkOnChain(detail) {
  const cfg=detail.config;
  if(!detail.fill.anchor)throw new Error('This fill is awaiting publication.');
  const nodes=Number(cfg.chainId)===SEPOLIA?readNodes:devAvailable(cfg)?[localNode]:[];
  if(!nodes.length)throw new Error('Open the local terminal on localhost to reach its development chain.');
  let last;
  for(const node of nodes) {
    let result;
    try{result=await Promise.all([rpc(node,'eth_chainId',[]),rpc(node,'eth_getTransactionReceipt',[detail.fill.anchor.txHash])]);}
    catch (err){last=err;continue;}
    return verifyReceipt(detail,result[1],Number(BigInt(result[0])));
  }
  throw new Error('Unable to read the transaction from the configured RPC endpoints. Retry verification.',{cause:last});
}
export async function localAccount(cfg) {
  if(!devAvailable(cfg))throw new Error('The funded demo signer is available only on localhost with the local chain profile.');
  const [id,accounts]=await Promise.all([rpc(localNode,'eth_chainId',[]),rpc(localNode,'eth_accounts',[])]);
  if(Number(BigInt(id))!==LOCAL||!isAddress(accounts?.[2]))throw new Error('The local development signer is unavailable.');
  return accounts[2];
}
export async function signDev(cfg,signer,data) {
  if((await localAccount(cfg)).toLowerCase()!==signer.toLowerCase())throw new Error('The local development account changed. Review the order again.');
  return rpc(localNode,'eth_signTypedData_v4',[signer,data]);
}
