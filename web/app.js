import './geography/map.js';
import {personalTape,publicTape,detailView,checkOnChain} from './assets/tape.js';
import {walletChoices,walletHint,authorizeOrder} from './assets/order-wallet.js';
import {isHash} from './assets/proof.js';
import {esc,title,number,credits,cents,dollars,time,reviewRows,mesaMeta,orderPrice,marketView,placementView,evidenceView,catalogView,portfolioView,createView} from './views.js';

const $ = (selector, node=document) => node.querySelector(selector);
const workspace=$('#workspace'), dialog=$('#dialog');
let route, model, manifest, requestSequence=0, sessionPromise, currentReview, sending=false, busy=false, toastTimer;
let tapeData=null, currentFill=null, tapeSequence=0, checkingFill=false;
const apiBase=/\/terminal\/(?:index\.html)?$/.test(location.pathname)?'../api/':'./api/';
let dismissed=false;
try{dismissed=localStorage.getItem('lineholt.start.dismissed')==='1';}catch{}
function startPanel(){ $('#start-panel').hidden=dismissed||route?.screen!=='market'; }
function rememberStart(hide){dismissed=hide;try{localStorage.setItem('lineholt.start.dismissed',hide?'1':'0');}catch{}startPanel();}
let draft={side:'buy',outcome:'yes',price:'42',quantity:'100'}, chartMode='depth', blotter='orders';

function displayTheme(t) {
  document.documentElement.dataset.theme=t;
  const label=t==='light'?'Use dark theme':'Use light theme';
  $('#theme').setAttribute('aria-label',label); $('#theme').title=label;
}
try {
  const saved=localStorage.getItem('lineholt.theme')||localStorage.getItem('lineholt.paper.theme');
  displayTheme(saved==='dark'?'dark':'light');
} catch {displayTheme('light');}
$('#theme').addEventListener('click',()=>{
  const next=document.documentElement.dataset.theme==='light'?'dark':'light';
  displayTheme(next);try {localStorage.setItem('lineholt.theme',next);} catch {}
});

function locationRoute() {
  const hash=location.hash.slice(1);
  if(hash==='workspace')return route||{screen:'market',path:'featured',action:'featured/action'};
  if(hash==='tape'||hash.startsWith('tape/'))return {screen:'tape',path:'tape?limit=50',fill:isHash(hash.slice(5))?hash.slice(5):null};
  if(hash.startsWith('event/')){
    const id=hash.slice(6);
    if(/^[a-f0-9]{24}$/.test(id))return {screen:'event',path:'events/'+id,action:'events/'+id+'/action'};
  }
  if(hash==='placement'||hash==='evidence'||hash==='mesa')return {screen:hash,path:'state',action:'action'};
  if(hash==='events'||hash==='create')return {screen:hash,path:'events',action:'events'};
  if(hash==='account')return {screen:'account'};
  return {screen:'market',path:'featured',action:'featured/action'};
}
function announce(message) {
  clearTimeout(toastTimer);const node=$('#toast');node.textContent=message;node.classList.add('visible');
  toastTimer=setTimeout(()=>node.classList.remove('visible'),6000);
}
function connection(message=''){
  const node=$('#connection');
  node.innerHTML=message?`<span>${esc(message)}</span><button type="button" class="text-link" data-act="reconnect">Reconnect</button>`:'';
}
async function api(path,body){
  const controller=new AbortController(),timeout=setTimeout(()=>controller.abort(),12000);
  try {
    const options={credentials:'same-origin',cache:'no-store',signal:controller.signal};
    if(body!==undefined)Object.assign(options,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});
    const response=await fetch(apiBase+path,options);
    const data=await response.json().catch(()=>({}));
    if(!response.ok){const error=new Error(data.error||`Local exchange returned HTTP ${response.status}.`);error.status=response.status;throw error;}
    return data;
  } finally {clearTimeout(timeout);}
}
function session(){
  if(!sessionPromise){
    const open=()=>api('session',{});
    sessionPromise=(navigator.locks?.request?navigator.locks.request('lineholt.paper.session',open):open()).catch(e=>{sessionPromise=null;throw e;});
  }
  return sessionPromise;
}
function wireMarket(requested){return requested.screen==='event'?requested.path.slice(7):requested.screen==='mesa'?'mesa':'featured';}
async function latestPublicTape() {
  const [visitors,automated]=await Promise.all([api('tape?audience=visitor&limit=25'),api('tape?audience=automated&limit=10')]);
  return {config:visitors.config,fills:[...visitors.fills.filter(f=>f.source!=='practice_automated'),...automated.fills.filter(f=>f.source==='practice_automated')]};
}
async function refreshTape(wanted=route) {
  if(!wanted||(!isMarket()&&wanted.screen!=='tape'))return;
  const seq=++tapeSequence;
  try {
    const query=wanted.screen==='tape'?'tape?limit=50':'tape?mine=true&limit=50&market='+encodeURIComponent(wireMarket(wanted));
    const data=wanted.screen==='tape'?await latestPublicTape():await read(query);
    if(seq!==tapeSequence||route!==wanted)return;
    tapeData=data;
    if(wanted.screen==='tape'){
      model=data;
      if(!dialog.open){
        const focused=workspace.contains(document.activeElement)?document.activeElement:null;
        const id=focused?.dataset.fillId, action=focused?.dataset.act;
        workspace.innerHTML=publicTape(data);
        const next=isHash(id)?$('[data-act="fill-detail"][data-fill-id="'+id+'"]'):action==='refresh-tape'?$('[data-act="refresh-tape"]'):null;
        next?.focus({preventScroll:true});
      }
    }else if($('#personal-fills'))$('#personal-fills').innerHTML=personalTape(data);
  }catch{
    if(route!==wanted||seq!==tapeSequence)return;
    if(wanted.screen==='tape')connection('Trade tape refresh is unavailable. Reconnect to try again.');
  }
}
async function openFill(id){
  if(!isHash(id)||sending)return;
  const from=route;
  currentFill=null;show('Trade record','<p>Opening the fill record…</p>');
  const placeholder=$('#dialog-content .dialog-body');
  try {
    const detail=await api('tape/'+id);
    if(route!==from||!dialog.open||!placeholder.isConnected)return;
    if(String(detail.fill?.fillId).toLowerCase()!==id.toLowerCase())throw new Error('Fill identity did not match.');
    currentFill=detail;show('Trade record',detailView(detail));
  }catch(e){if(dialog.open&&placeholder.isConnected)show('Trade record','<p>'+esc(e.message)+'</p>');}
}
async function verifySelected(button){
  if(checkingFill||!currentFill)return;
  const detail=currentFill,status=$('#fill-proof-status');
  button.disabled=true;checkingFill=true;status.dataset.state='checking';status.textContent='Reading the chain receipt and recomputing the proof…';
  try{
    const verified=await checkOnChain(detail);
    status.dataset.state='verified';
    status.textContent='Verified on chain. All fill fields and '+verified.siblings+' Merkle siblings match the recorded batch root at block '+number(verified.block)+'.';
  }catch(e){status.dataset.state='failed';status.textContent=e.message;}
  finally{button.disabled=false;checkingFill=false;}
}
async function read(path){
  await session();
  try {return await api(path);}
  catch(e){if(e.status!==401)throw e;sessionPromise=null;await session();return api(path);}
}
async function evidence(){
  if(manifest)return manifest;
  const r=await fetch('./geography/evidence.json',{cache:'no-store'});
  if(!r.ok)throw new Error('The local evidence manifest is unavailable.');
  const m=await r.json();
  if(!Number.isFinite(m.singleRecordOverlapHa)||!Number.isFinite(m.thresholdHa)||!m.zoneSha256||!m.perimeterSha256)throw new Error('The local evidence manifest is incomplete.');
  manifest=m;return m;
}
function isMarket(){return ['market','mesa','event'].includes(route.screen);}
function choose(side,outcome,price){
  draft.side=side;draft.outcome=outcome;
  const ref=outcome==='yes'?model.market.lastPrice:100-model.market.lastPrice;
  draft.price=String(price??orderPrice(model,side,outcome)??Math.min(99,Math.max(1,ref)));
}
async function load({initial=false}={}){
  const seq=++requestSequence, requested=route;
  busy=true;
  try {
    const page=requested.screen==='account'?Promise.all([read('featured'),read('state'),read('events')]):
      requested.screen==='tape'?latestPublicTape():read(requested.path);
    const [next,,personal]=await Promise.all([page,
      requested.screen==='evidence'?evidence():null,
      initial&&['market','mesa','event'].includes(requested.screen)?read('tape?mine=true&limit=50&market='+encodeURIComponent(wireMarket(requested))).catch(()=>null):null]);
    if(seq!==requestSequence||route!==requested)return;
    if(!initial&&model&&model.version!=null&&next.version<model.version)return;
    const first=!model, previous=model;
    if(requested.screen==='tape')tapeData=next;
    else if(initial)tapeData=personal;
    model=next;
    if(isMarket()&&(first||initial)){
      draft.quantity=route.screen==='market'?'100':'10';choose('buy','yes');
      chartMode=(model.chart||model.market.chart||[]).length?'price':'depth';blotter='orders';
    }
    connection();
    if(first||initial||!previous||previous.version!==next.version||previous.market?.status!==next.market?.status||
      previous.account?.available!==next.account?.available||previous.account?.reserved!==next.account?.reserved||route.screen==='events'||route.screen==='tape')render();
    if(initial&&requested.fill)openFill(requested.fill);
  } catch(e){
    if(seq!==requestSequence||route!==requested)return;
    connection(e.message);
    if(!model)workspace.innerHTML='<section class="loading"><h1>Exchange unavailable</h1><p>Reconnect when the local Rust server is ready.</p></section>';
  } finally {if(seq===requestSequence)busy=false;}
}
function navigate(){
  if(location.hash==='#workspace'&&route)return;
  route=locationRoute();tapeData=null;currentFill=null;++tapeSequence;startPanel();
  if(dialog.open&&!sending)dialog.close();
  model=null;workspace.innerHTML='<section class="loading"><p>Opening workspace…</p></section>';
  const active=({mesa:'evidence',event:'events',create:'events'})[route.screen]||route.screen;
  for(const link of document.querySelectorAll('[data-nav]')){
    if(link.dataset.nav===active)link.setAttribute('aria-current','page');else link.removeAttribute('aria-current');
  }
  connection();load({initial:true});window.scrollTo(0,0);
}
function render(){
  const screen=route.screen;
  if(isMarket())workspace.innerHTML=marketView(model,screen,draft,chartMode,blotter);
  else if(screen==='tape')workspace.innerHTML=publicTape(model);
  else if(screen==='placement')workspace.innerHTML=placementView(model.placement);
  else if(screen==='evidence')workspace.innerHTML=evidenceView(model,manifest);
  else if(screen==='create')workspace.innerHTML=createView();
  else if(screen==='account')workspace.innerHTML=portfolioView(...model);
  else workspace.innerHTML=catalogView(model);
  if(isMarket()){
    const ref=draft.outcome==='yes'?model.market.lastPrice:100-model.market.lastPrice;
    $('lineholt-chart').setData(chartMode,model.market.book[draft.outcome],model.chart||model.market.chart,draft.outcome,ref,model.market.status==='open');
    orderTotal();if($('#personal-fills'))$('#personal-fills').innerHTML=personalTape(tapeData);
  }
  if(screen==='placement')bidTotal();
  document.title=($('h1',workspace)?.textContent||'Paper exchange')+' | Lineholt';
}
function orderTotal(){
  const node=$('#order-total');if(!node)return;
  const p=Number(draft.price),q=Number(draft.quantity);
  node.textContent=p>0&&p<=99&&q>0&&q<=10000&&Number.isInteger(q)&&Number.isInteger(p)?credits(p*q):'—';
}
function bidTotal(){
  const form=$('#bid-form');if(!form)return;
  const premium=Number(form.elements.amount.value)*Number(form.elements.rate.value)/100;
  $('#line-premium').textContent=premium>0?dollars(Math.round(premium)):'—';
}
function show(titleText,body,review=null){
  currentReview=review;
  $('#dialog-content').innerHTML=`<div class="dialog-head"><h2 id="dialog-title">${esc(titleText)}</h2><button data-act="close" type="button" aria-label="Close dialog">×</button></div>
    <div class="dialog-body">${body}<p id="dialog-error" role="alert"></p></div>`;
  if(!dialog.open)dialog.showModal();
}
function confirmAction(name, rows, action, submit, note=''){
  const publish=route.screen==='create';
  const expected=publish||(route.screen==='event'&&action.type==='order')?{}:{expectedVersion:model.version};
  const request={endpoint:route.action,from:route,signingConfig:tapeData?.config,body:{...action,...expected,requestId:crypto.randomUUID()}};
  show(name,`${note?`<p>${esc(note)}</p>`:''}${reviewRows(rows)}${action.type==='order'?walletChoices(request.signingConfig):''}<button type="button" class="primary confirm" data-act="confirm">${esc(submit)}</button>`,request);
}
async function send(){
  if(!currentReview||sending)return;
  const job=currentReview,button=$('[data-act="confirm"]',dialog);
  sending=true;button.disabled=true;$('#dialog-error').textContent='';
  ++requestSequence;busy=false;
  let submitted=false;
  const choice=$('#wallet-choice');
  if(choice)choice.disabled=true;
  try {
    if(job.body.type==='order'&&choice?.value&&choice.value!=='paper'&&!job.body.wallet){
      job.body.wallet=await authorizeOrder({mode:choice.value,market:wireMarket(job.from),config:job.signingConfig,order:job.body,api});
    }
    submitted=true;
    const result=await api(job.endpoint,job.body);
    dialog.close();
    if(job.from!==route){await load();return;}
    if(route.screen==='create'){
      location.hash='event/'+result.meta.id;
      announce('Event published on this local exchange.');return;
    }
    model=result;
    if(isMarket()){
      if(job.body.type==='order'){blotter=model.orders.length?'orders':'positions';choose(draft.side,draft.outcome);}
      if(job.body.type==='reset'){choose('buy','yes');chartMode='depth';blotter='orders';}
    }
    render();connection();if(isMarket())refreshTape();
    const kind=job.body.type;
    const text=model.activity?.[0]?.text;
    const messages={order:'Paper order submitted.',cancel:'Resting order cancelled.',bid:'Paper desk bid recorded.',withdraw:'Desk bid withdrawn.',resolve:'Result published.',replay:'Paper market settled.',reset:'Los Angeles scenario reset.'};
    announce(text||messages[kind]||'Paper action recorded.');
  } catch(e){
    if(!submitted){$('#dialog-error').textContent=e.message||'Wallet signing was cancelled.';if(choice)choice.disabled=false;return;}
    const uncertain=!e.status||e.status>=500;
    $('#dialog-error').textContent=uncertain?'Confirmation is unavailable. Retry the same request to check its result.':e.message;
    if(uncertain)button.textContent='Retry confirmation';
    else {
      currentReview=null;button.dataset.act='close';button.textContent='Return to desk';
      if(e.status===409)await load();
      if(e.status===401){sessionPromise=null;connection('This session expired. Reconnect to open a new paper account.');}
    }
  } finally {button.disabled=false;sending=false;}
}
function localOrHttps(value){
  const raw=String(value||'');
  if(raw.trim()!==raw||/[\u0000-\u001f\u007f\\]/.test(raw))return '';
  try {
    if(raw.startsWith('/')){
      const local=new URL(raw,location.origin);
      return !raw.startsWith('//')&&local.origin===location.origin?raw:'';
    }
    const url=new URL(raw);
    return url.protocol==='https:'&&!url.username&&!url.password?url.href:'';
  }catch {return '';}
}
function rules(){
  const meta=route.screen==='mesa'?mesaMeta:model.meta;
  const isCommunity=route.screen==='event',open=model.market.status==='open',settled=model.market.status==='settled';
  const value=localOrHttps(meta.source),result=model.market.result;
  const source=value.startsWith('/api/')?new URL(apiBase+value.slice(5),document.baseURI).href:
    value.startsWith('/geography/')?new URL('./'+value.slice(1),document.baseURI).href:value;
  let body=`<h3>${esc(meta.title)}</h3><p>${esc(meta.question)}</p><p>${esc(meta.rules)}</p>`;
  if(route.screen==='market'&&meta.scenarios)body+=reviewRows([
    ['Yes observation',number(meta.scenarios.yes.acres)+' simulated acres'],
    ['No observation',number(meta.scenarios.no.acres)+' simulated acres'],
    ['Void observation','Missing evidence']
  ]);
  if(source)body+=`<a class="text-link" href="${esc(source)}" target="_blank" rel="noopener noreferrer">Open source record</a>`;
  if(route.screen==='mesa')body+='<p><a href="#evidence" data-act="close">Open the local archive and verify both files</a></p>';
  if(settled)body+=`<p class="result">Settled ${esc(title(result))}.</p>`;
  else if(isCommunity&&(open||!meta.isCreator))body+=`<p>Trading closes ${esc(time(meta.closeAt))}. The creator publishes the result after close.</p>`;
  else body+=`<div class="scenario"><h3>${isCommunity?'Publish outcome':'Settlement rehearsal'}</h3>
    <p>${isCommunity?'Your decision settles every participating paper wallet.':route.screen==='mesa'?'The archived full-day result is Void. Yes and No are hypothetical rehearsals.':'Choose the Los Angeles exercise outcome. Each option affects this seeded scenario only.'}</p>
    <div class="button-row">${['yes','no','void'].map(o=>`<button type="button" class="secondary" data-act="scenario" data-result="${o}">${isCommunity?'Resolve':'Replay'} ${title(o)}</button>`).join('')}</div></div>`;
  show('Rules & settlement',body);
}
async function verifyArchive(button){
  const status=$('#archive-status');
  button.disabled=true;status.className='';status.textContent='Verifying archived bytes…';
  async function digest(file){
    const response=await fetch('./geography/'+file,{cache:'no-store'});
    if(!response.ok)throw new Error('One or more archived files could not be opened.');
    const hash=await crypto.subtle.digest('SHA-256',await response.arrayBuffer());
    return Array.from(new Uint8Array(hash),byte=>byte.toString(16).padStart(2,'0')).join('');
  }
  try {
    if(!globalThis.crypto?.subtle)throw new Error('Open this demo on localhost or HTTPS to enable browser SHA-256 verification.');
    const [perimeter,zone]=await Promise.all([digest('perimeter.geojson'),digest('zone.geojson')]);
    if(perimeter!==manifest.perimeterSha256||zone!==manifest.zoneSha256)throw new Error('Archive verification failed. At least one file differs from its published fingerprint.');
    status.className='verified';status.textContent=`Both SHA-256 checksums match. Recorded overlap ${manifest.singleRecordOverlapHa.toFixed(4)} ha, threshold ${manifest.thresholdHa.toFixed(4)} ha.`;
  } catch(e){status.className='failed';status.textContent=e.message;}
  finally {button.disabled=false;}
}
document.addEventListener('change',async event=>{
  if(event.target.id!=='wallet-choice'||!currentReview)return;
  const select=event.target,mode=select.value,status=$('#wallet-info');
  $('[data-act="confirm"]',dialog).textContent=mode==='paper'?'Place paper order':'Sign and place paper order';
  status.textContent='Loading account details…';
  try{const msg=await walletHint(currentReview.signingConfig,mode);if(select.value===mode)status.textContent=msg;}
  catch(e){if(select.value===mode)status.textContent=e.message;}
});
document.addEventListener('input',event=>{
  const input=event.target;
  if(input.closest('#order-form')){if(input.name==='price'||input.name==='quantity')draft[input.name]=input.value;orderTotal();}
  if(input.closest('#bid-form'))bidTotal();
  if(input.name==='source')input.setCustomValidity('');
});
document.addEventListener('submit',event=>{
  const form=event.target;
  if(!['order-form','bid-form','event-form'].includes(form.id))return;
  event.preventDefault();if(!form.reportValidity()||!model||sending)return;
  const f=Object.fromEntries(new FormData(form));
  if(form.id==='order-form'){
    const price=Number(f.price),quantity=Number(f.quantity);
    confirmAction('Review paper order',[['Market',route.screen==='mesa'?mesaMeta.title:model.meta.title],['Order',title(draft.side)+' '+title(draft.outcome)],['Quantity',number(quantity)+' shares'],['Limit',cents(price)],[draft.side==='buy'?'Maximum cost':'Minimum proceeds if filled',credits(price*quantity)]],{type:'order',side:draft.side,outcome:draft.outcome,price,quantity},'Place paper order','Fills execute at your limit or better. Unfilled shares rest until cancelled or settled.');
  }else if(form.id==='bid-form'){
    const amount=Number(f.amount),rateBps=Math.round(Number(f.rate)*100);
    confirmAction('Review desk bid',[['Capacity',dollars(amount)],['Annual rate',(rateBps/100).toFixed(2)+'%'],['Line premium',dollars(Math.round(amount*rateBps/10000))]],{type:'bid',amount,rateBps},'Submit paper bid','This submits an indication on a fictional dwelling placement.');
  }else{
    const source=localOrHttps(f.source);
    if(!source){form.elements.source.setCustomValidity('Use an HTTPS reference or a local path beginning with a single slash.');form.elements.source.reportValidity();return;}
    const closeAt=Math.floor(new Date(f.closeAt).getTime()/1000);
    confirmAction('Review new event',[['Event',f.title],['Question',f.question],['Rules',f.rules],['Evidence source',source],['Closes',time(closeAt)]],
      {title:f.title.trim(),question:f.question.trim(),rules:f.rules.trim(),source,closeAt},'Publish event');
  }
});
function selectedLevel(side,price){
  if(!isMarket()||model.market.status!=='open')return;
  choose(side,draft.outcome,price);render();$('#price')?.focus({preventScroll:false});
}
document.addEventListener('depth-level',e=>selectedLevel(e.detail.side,e.detail.price));
document.addEventListener('click',e=>{
  const button=e.target.closest('[data-act]');if(!button)return;
  const {act,value,result,id}=button.dataset;
  if(act==='dismiss-start'){rememberStart(true);workspace.focus({preventScroll:true});return;}
  if(act==='show-start'){rememberStart(false);if(route?.screen!=='market')location.hash='market';else $('#start-panel').scrollIntoView();return;}
  if(act==='start-trade'&&route?.screen==='market'){e.preventDefault();$('#price')?.focus();return;}
  if(act==='refresh-tape'){refreshCurrentTape();return;}
  if(act==='fill-detail'){openFill(button.dataset.fillId);return;}
  if(act==='verify-fill'){verifySelected(button);return;}
  if(act==='close'){if(!sending)dialog.close();return;}
  if(act==='reconnect'){sessionPromise=null;load();return;}
  if(act==='about'){
    show('Testnet settlement receipts', `
      <p>Two published paper settlements have receipts on Arbitrum Sepolia (testnet). Each receipt records the outcome, settlement time and evidence hashes.</p>
      <p><a href="https://sepolia.arbiscan.io/tx/0xb63fd8e271f0025f362377b407a3a6fb5fc22d4a02966c515cebb95898fbbafa" target="_blank" rel="noopener noreferrer">Mesa wildfire · Void receipt</a><br>The archive covers only part of the observation window.</p>
      <p><a href="https://sepolia.arbiscan.io/tx/0x496d295dc74fcc7e3ba25bea85e314860f3b9c94f821e4515de9418a553b732c" target="_blank" rel="noopener noreferrer">Los Angeles wildfire · Yes receipt</a><br>A synthetic observation of 120 acres exceeded the 100-acre exercise threshold.</p>
      <p>Paper matching and settlement run locally. When a chain connection is configured, matched fills also appear on the public trade tape.</p>
      <a href="https://sepolia.arbiscan.io/address/0xf5e00Cc6e92c939F022CAcbc4a824fC26b47101F" target="_blank" rel="noopener noreferrer">View the receipt contract on Arbiscan</a>`);
    return;
  }
  if(!model||sending)return;
  if(act==='confirm'){send();return;}
  if(act==='level'){selectedLevel(button.dataset.side,Number(button.dataset.price));return;}
  if(act==='side'||act==='outcome'||act==='chart'||act==='blotter'){
    if(act==='side')choose(value,draft.outcome);if(act==='outcome')choose(draft.side,value);
    if(act==='chart')chartMode=value;if(act==='blotter')blotter=value;
    render();$(`[data-act="${act}"][data-value="${value}"]`)?.focus({preventScroll:true});return;
  }
  if(act==='rules'){rules();return;}
  if(act==='verify-archive'){verifyArchive(button);return;}
  if(act==='scenario'){
    const community=route.screen==='event';
    const market=route.screen==='evidence'||route.screen==='mesa'?mesaMeta.title:model.meta.title;
    confirmAction('Confirm settlement',[['Market',market],['Outcome',title(result)],['Payout',result==='void'?'50¢ per Yes or No share':'100¢ per winning share']],{type:community?'resolve':'replay',result},(community?'Publish ':'Settle ')+title(result),'This releases resting orders and redeems the remaining positions.');return;
  }
  if(act==='cancel'){
    const o=model.orders.find(x=>x.id===Number(id));if(!o)return;
    confirmAction('Cancel resting order',[['Order',title(o.side)+' '+title(o.outcome)],['Remaining',number(o.remaining)+' shares'],['Limit',cents(o.price)]],{type:'cancel',orderId:o.id},'Cancel resting order');return;
  }
  if(act==='withdraw'){confirmAction('Withdraw your bid',[['Placement','Fictional wildfire dwelling']],{type:'withdraw'},'Withdraw bid');return;}
  if(act==='reset')confirmAction('Reset Los Angeles scenario',[['Starting balance','10,000.00 cr']],{type:'reset'},'Reset scenario','This clears only the featured scenario’s paper positions and resting orders.');
});
function refreshCurrentTape(){if(route?.screen==='tape')load();else refreshTape();}
dialog.addEventListener('cancel',e=>{if(sending)e.preventDefault();});
dialog.addEventListener('close',()=>{currentReview=null;currentFill=null;});
window.addEventListener('hashchange',navigate);
document.addEventListener('visibilitychange',()=>{if(document.visibilityState==='visible'&&route?.screen==='event'&&!sending&&!dialog.open)load();});
setInterval(()=>{
  if(!busy&&!sending&&!dialog.open&&document.visibilityState==='visible'&&(route?.screen==='tape'||(isMarket()&&$('#personal-fills'))))refreshTape();
  if(!busy&&!sending&&!dialog.open&&route?.screen==='event'&&document.visibilityState==='visible'&&!workspace.contains(document.activeElement))load();
},6000);
navigate();
