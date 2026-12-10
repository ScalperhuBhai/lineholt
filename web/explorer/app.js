import {fillOrigin} from '../assets/fill-origin.js';
import {SEPOLIA, net, useLocal, dailyBudget, reserve, network, history, batchTime, batchCost, verify} from './chain.js';

const $ = id => document.getElementById(id);
const fmt = new Intl.NumberFormat('en-US');
const date = new Intl.DateTimeFormat('en-GB',{timeZone:'UTC',day:'numeric',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit',hourCycle:'h23'});
const at = n => n ? date.format(n*1000)+' UTC' : '—';
const small = hash => hash.slice(0,8)+'…'+hash.slice(-6);
const safe = v => String(v).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const signed = f => /^0x[\da-f]{40}$/i.test(f.signer) && !/^0x0{40}$/i.test(f.signer);
function units(value,decimals,places) {
  const scale=10n**BigInt(decimals);
  const fraction=(value%scale).toString().padStart(decimals,'0').slice(0,places).replace(/0+$/,'');
  return (value/scale).toString()+(fraction?'.'+fraction:'');
}
// Anvil has no public block explorer, so local references stay as plain text with the full hash in a tooltip.
const txLink = (tx,label='Transaction ↗') => net.scan ? '<a href="'+net.scan+'/tx/'+safe(tx)+'">'+safe(label)+'</a>'
  : '<span class="ref" title="'+safe(tx)+'">'+safe(label.replace(' ↗',''))+'</span>';
const blockLink = (n,label='Block '+fmt.format(n)) => net.scan ? '<a href="'+net.scan+'/block/'+Number(n)+'">'+safe(label)+'</a>'
  : '<span class="ref">'+safe(label.replace(' ↗',''))+'</span>';
const metadata = new Map(), batchTimes = new Map();
let feedSignature='', settlementSignature='';
let batches=[], byTx=new Map(), visible=8, busy=false, run=0, chainUpdated=0, engineReady=false, proofRequest=0, engineMode='unknown', detected=false;
const sameDeployment = config => Number(config?.chainId)===net.chain && config?.contract?.toLowerCase()===net.tape.toLowerCase();
// Decide once which chain this page reads. Only a local engine bound to Anvil switches away from Sepolia.
async function detect() {
  try {
    const res=await fetch('../api/tape?limit=1',{cache:'no-store',signal:AbortSignal.timeout(6000)});
    const config=res.ok ? (await res.json()).config : null;
    if(Number(config?.chainId)===31337 && /^0x[0-9a-f]{40}$/i.test(config?.contract||''))useLocal(config.contract.toLowerCase());
    engineMode=sameDeployment(config)?'same':config?'other':'unknown';
  } catch {engineMode='unknown';}
  detected=true;
  presentMode();
}
function presentMode() {
  document.documentElement.dataset.network=net.local?'local':'sepolia';
  $('network-name').textContent=net.name+' · Chain '+net.chain;
  if(net.local){
    $('page-title').textContent='Lineholt on local Anvil';
    $('kicker').textContent='Local chain explorer';
    $('dek').textContent='This Docker checkout batches its own paper fills on a local Anvil chain. The hosted pilot publishes to Arbitrum Sepolia.';
    $('runway-label').textContent='Runway';
    $('cap-note').textContent='Anvil funds the local development recorder. No testnet gas is spent.';
    $('local-card').hidden=false;
    $('local-tape').textContent=net.tape;
    $('receipt-list').innerHTML='<p>Settlement receipts are published only on Arbitrum Sepolia. The local profile settles practice markets inside the engine. <a href="https://vixitai.com/lineholt/explorer/#settlements">View the public receipts ↗</a></p>';
  } else if(engineMode==='other') {
    $('mode-note').hidden=false;
  }
}
async function api(path) {
  const abort = new AbortController(), timer=setTimeout(()=>abort.abort(),6000);
  try {
    const res=await fetch('../api/tape'+path,{cache:'no-store',signal:abort.signal});
    if(!res.ok)throw new Error('Engine API unavailable.');
    const data=await res.json();
    if(!sameDeployment(data.config)) throw new Error('Engine is on a different deployment.');
    return data;
  } finally {clearTimeout(timer);}
}
function worker(config) {
  const states={ready:'Live',paused:'Paused',gas_low:'Paused · low gas',cap_reached:'Paused · daily cap',offline:'Disconnected',disconnected:'Disconnected'};
  if(!config && engineMode==='other'){
    $('worker').textContent='Reported by hosted engine';
    $('heartbeat').textContent='This engine runs offline. Chain data below comes straight from public Arbitrum RPCs.';
    return;
  }
  $('worker').textContent=config ? states[config.status] || 'Unknown' : 'Unavailable';
  $('heartbeat').textContent=config?.lastHeartbeat ? 'Worker heartbeat '+at(config.lastHeartbeat)+'.' : 'Worker heartbeat unavailable.';
}
async function engine() {
  try {
    const {config,fills}=await api('?limit=100');
    if(!Array.isArray(fills))throw new Error('Invalid engine response.');
    for(const item of fills)metadata.set(item.fillId,item);
    engineReady=true;
    worker(config);
  } catch {engineReady=false;worker(null);}
}
function marketName(marketId,record) {
  if(record?.market==='featured' || marketId==='0xfa5b052c47aec6a774b5d1e339b7f1f8ce171ed11e7ede48f11df9a2e18f3383')return 'Los Angeles wildfire';
  if(record?.market==='mesa')return 'Mesa wildfire';
  if(/^7072616374696365[0-9a-f]{8}$/i.test(record?.market))return 'Hourly practice market';
  return 'Market '+small(marketId);
}
function badges(f) {
  const info=metadata.get(f.fillId);
  const origin=fillOrigin(info || f);
  const tag=({automated:'Automated desk',audit:'Audit order',release:'Release test',visitor:info?(net.local?'Local order':'Visitor order'):'Source unavailable'})[origin];
  return '<span class="badge">'+safe(tag)+'</span>'+(signed(f)?' <span class="badge signed">Wallet-signed</span>':'');
}
function fillRow(f) {
  return '<div class="fill"><div><strong>'+(f.side===0?'Buy ':'Sell ')+(f.outcome===0?'Yes':'No')+'</strong>'+
    '<small>Fill #'+safe(f.seq)+'</small></div><div>'+fmt.format(BigInt(f.shares))+' × '+safe(f.price)+'¢<div class="links">'+txLink(f.tx,'Tx ↗')+' '+blockLink(f.block,'Block ↗')+'</div></div>'+
    '<div class="badges">'+badges(f)+'</div><button class="verify" type="button" data-tx="'+safe(f.tx)+'" data-fill="'+safe(f.fillId)+'" aria-label="Verify fill number '+safe(f.seq)+'">Verify fill</button></div>';
}
function drawFeed() {
  const shown=batches.slice(0,visible);
  const articles=shown.map(b=>{
    const fills=byTx.get(b.tx)||[], info=metadata.get(fills[0]?.fillId);
    return '<article class="batch" data-batch="'+safe(b.tx)+'"><div class="batch-header"><div><h3>'+safe(marketName(b.marketId,info))+
      ' <span>'+fmt.format(fills.length)+' '+(fills.length===1?'fill':'fills')+' · '+safe(batchTimes.get(b.blockHash)?at(batchTimes.get(b.blockHash)):'Block '+fmt.format(b.block))+'</span></h3>'+
      '<div class="batch-links">'+txLink(b.tx,small(b.tx)+' ↗')+' '+blockLink(b.block)+'</div></div>'+
      '<button type="button" class="verify" data-tx="'+safe(b.tx)+'">Verify batch</button></div><div class="fills">'+fills.map(fillRow).join('')+'</div></article>';
  }).join('')||'<p class="empty">No confirmed batches found.</p>';
  const focused=$('feed').contains(document.activeElement)?document.activeElement:null;
  if(feedSignature!==articles){
    feedSignature=articles;
    const selector=focused?.dataset.tx?'button[data-tx="'+CSS.escape(focused.dataset.tx)+'"]'+(focused.dataset.fill?'[data-fill="'+CSS.escape(focused.dataset.fill)+'"]':':not([data-fill])'):null;
    const href=focused?.getAttribute('href');
    $('feed').innerHTML=articles;
    if(selector)$('feed').querySelector(selector)?.focus({preventScroll:true});
    else if(href)$('feed').querySelector('a[href="'+CSS.escape(href)+'"]')?.focus({preventScroll:true});
  }
  $('more').hidden=shown.length>=batches.length;
}
const settlementNames = new Map([
  ['0xd8d6efdb38846389769015d6d31cbf6aeca2077b8c4a2788432b0479811526fb','Mesa wildfire replay'],
  ['0xa8960f185151c43f0d77eddf77c1de1adfb69560d00cb506af5daa1b436d15bf','Fictional Los Angeles wildfire']
]);
function facts(items) {
  return '<dl class="facts">'+items.map(([label,value])=>'<div><dt>'+safe(label)+'</dt><dd>'+safe(value)+'</dd></div>').join('')+'</dl>';
}
function drawSettlements(items) {
  const html=items.map(r=>'<article class="settlement"><div class="receipt-head"><h3>'+safe(settlementNames.get(r.marketId)||'Market '+small(r.marketId))+
    '</h3><span class="badge">'+safe(['Yes','No','Void'][r.outcome]||'Unknown')+'</span></div><p>Settled '+safe(at(r.at))+'</p>'+
    '<div class="links">'+txLink(r.tx)+' '+blockLink(r.block)+'</div><details data-id="'+safe(r.marketId)+'"><summary>Evidence commitments</summary>'+
    facts([['Zone SHA-256',r.zone],['Perimeter SHA-256',r.perimeter],['Evidence SHA-256',r.evidence],['Market ID',r.marketId]])+'</details></article>').join('')||'<p>No settlement receipts found.</p>';
  if(settlementSignature!==html) {
    settlementSignature=html;
    const opened=Array.from($('receipt-list').querySelectorAll('details[open]')).map(el=>el.dataset.id);
    $('receipt-list').innerHTML=html;
    for(const id of opened)$('receipt-list').querySelector('details[data-id="'+CSS.escape(id)+'"]')?.setAttribute('open','');
  }
}
async function pool(items,fn) {
  let i=0;
  await Promise.all(Array.from({length:Math.min(4,items.length)},async()=>{
    while(i<items.length){const item=items[i++];await fn(item);}
  }));
}
async function loadVisible() {
  const slice=batches.slice(0,visible);
  await Promise.all([
    pool(slice,async b=>{
      if(!batchTimes.has(b.blockHash))try{batchTimes.set(b.blockHash,await batchTime(b));}catch{}
    }),
    engineReady && pool(slice.flatMap(b=>byTx.get(b.tx)||[]).filter(f=>!metadata.has(f.fillId)),async f=>{
      try{const data=await api('/'+f.fillId);if(data.fill?.fillId===f.fillId)metadata.set(f.fillId,data.fill);}catch{}
    })
  ]);
  drawFeed();
}
function networkFields(n) {
  $('head').innerHTML=blockLink(n.head,fmt.format(n.head));
  $('gas').textContent=units(n.gas,9,6)+' gwei';
  const amount=units(n.balance,18,9)+(net.local?' dev ETH':' ETH');
  $('balance').innerHTML=net.scan?'<a href="'+net.scan+'/address/'+net.recorder+'" title="View recorder on Arbiscan">'+safe(amount)+'</a>':safe(amount);
  if(net.local){$('runway').textContent='Not metered locally';return;}
  const days=(n.balance>reserve?n.balance-reserve:0n)/dailyBudget;
  $('runway').textContent=days.toString()+' whole days';
}
async function update() {
  if(busy || document.hidden || !detected)return;
  busy=true;
  const thisRun=++run;
  $('refresh').disabled=true;
  $('sync').textContent=net.local?'Reading the local Anvil node…':'Reading public Arbitrum RPCs…';
  const engineJob=engine();
  try {
    const n=await network();
    networkFields(n);
    const logs=await history(n.head);
    const fills=logs.filter(e=>e.kind==='fill');
    batches=logs.filter(e=>e.kind==='batch');
    byTx=new Map();
    for(const f of fills.slice().reverse()){
      if(!byTx.has(f.tx))byTx.set(f.tx,[]);
      byTx.get(f.tx).push(f);
    }
    $('fill-count').textContent=fmt.format(fills.length);
    $('batch-count').textContent=fmt.format(batches.length);
    $('market-count').textContent=fmt.format(new Set(batches.map(b=>b.marketId)).size);
    $('signed-count').textContent=fmt.format(fills.filter(signed).length);
    if(!net.local)drawSettlements(logs.filter(e=>e.kind==='settlement'));
    await engineJob;
    drawFeed();
    const now=Date.now()/1000;
    chainUpdated=now;
    $('sync').textContent='Chain checked '+at(now)+'. Updates every 30 seconds.'+(engineReady?'':' Engine source labels may be unavailable.');
    const unique=Array.from(new Map(batches.map(b=>[b.tx,b])).values());
    let sum=0n,missing=0;
    const timeFor=async (id,b)=>{
      try{
        const ts=b?await batchTime(b):null;
        if(b)batchTimes.set(b.blockHash,ts);
        $(id).textContent=at(ts);
      }catch{$(id).textContent='Unavailable';}
    };
    await Promise.all([loadVisible(),timeFor('first',batches.at(-1)),timeFor('last',batches[0]),
      pool(unique,async b=>{try{const fee=await batchCost(b);sum+=fee;}catch{missing++;}})
    ]);
    if(thisRun===run){
      $('spent').className='fee';
      $('spent').innerHTML=missing?'Unavailable':units(sum,12,3)+' <small>µETH</small>';
      $('spent').title=missing?'Some batch receipts were unavailable.':units(sum,18,18)+(net.local?' local dev ETH':' test ETH')+' paid for confirmed TradeTape batches.';
    }
  } catch {
    $('sync').textContent='Chain data unavailable.'+(chainUpdated?' Showing the last chain check from '+at(chainUpdated)+'.':'')+(net.local?' Check that the Anvil container is running.':' Retry or open the contracts on Arbiscan.');
    if(!chainUpdated){$('feed').innerHTML='<p class="empty">Awaiting a successful chain read.</p>';if(!net.local)$('receipt-list').innerHTML='<p>Registry logs unavailable.</p>';}
  } finally {
    await engineJob;
    $('refresh').disabled=false;
    busy=false;
  }
}
$('feed').addEventListener('click',async event=>{
  const btn=event.target.closest('button[data-tx]');
  if(!btn)return;
  const b=batches.find(b=>b.tx===btn.dataset.tx);
  if(!b)return;
  const fillId=btn.dataset.fill;
  const call=++proofRequest;
  $('proof-title').textContent=fillId?'Fill proof':'Batch proof';
  $('proof-state').textContent='Reading the chain receipt and recomputing the Merkle root…';
  $('proof-result').replaceChildren();
  $('proof-dialog').showModal();
  try {
    const detail=fillId && engineReady ? await api('/'+fillId).catch(()=>null) : null;
    const result=await verify(b,fillId,detail);
    if(call!==proofRequest)return;
    $('proof-state').textContent=fillId ? (detail?'Verified. The engine’s fill and Merkle path match the chain receipt.':'Verified from chain logs. The engine proof is unavailable.') :
      'Verified. All '+fmt.format(result.count)+' '+(result.count===1?'fill recomputes':'fills recompute')+' to the batch root.';
    $('proof-result').innerHTML=facts([['Batch root',result.root],...(fillId?[['Fill ID',fillId],['Leaf hash',result.leaf],['Proof siblings',result.proof.length]]:[]),['Block',fmt.format(b.block)]])+txLink(b.tx);
  } catch(err) {
    if(call===proofRequest)$('proof-state').textContent='Could not verify. '+(err.message||'Retry shortly.');
  }
});
$('close-proof').addEventListener('click',()=>$('proof-dialog').close());
$('proof-dialog').addEventListener('close',()=>{proofRequest++;});
$('refresh').addEventListener('click',update);
$('more').addEventListener('click',()=>{visible+=8;drawFeed();loadVisible();});
document.addEventListener('visibilitychange',()=>{if(!document.hidden)update();});
setInterval(update,30_000);
detect().then(update);
