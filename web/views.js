import {cumulative} from './assets/charts.js';

export const esc = value => String(value ?? '').replace(/[&<>"']/g, ch => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[ch]));
export const title = s => s ? s[0].toUpperCase() + s.slice(1) : '';
const integer = new Intl.NumberFormat('en-US', {maximumFractionDigits:0});
export const number = n => integer.format(n);
export const dollars = n => '$' + number(n);
export const credits = n => (n / 100).toLocaleString('en-US', {minimumFractionDigits:2, maximumFractionDigits:2}) + ' cr';
export const cents = n => Number.isFinite(n) ? n + '¢' : '—';
export const time = t => new Date(t * 1000).toLocaleString('en-US', {month:'short',day:'numeric',hour:'2-digit',minute:'2-digit',timeZone:'UTC',hourCycle:'h23'}) + ' UTC';
const pill = (value, tone='') => `<span class="pill ${tone}">${esc(value)}</span>`;
const heading = (eyebrow, name, detail, extra='') => `<div class="heading"><div><div class="eyebrow">${esc(eyebrow)}</div><h1>${esc(name)}</h1><p>${esc(detail)}</p></div>${extra}</div>`;
const pair = (key, value) => `<div><dt>${esc(key)}</dt><dd>${esc(value)}</dd></div>`;
export const reviewRows = entries => `<dl class="data-list">${entries.map(([key,value])=>pair(key,value)).join('')}</dl>`;
function tabs(items, value, act, name) {
  return `<div class="tabs" role="group" aria-label="${name}">${items.map(([key,label]) => `<button type="button" data-act="${act}" data-value="${key}" aria-pressed="${key===value}">${esc(label)}</button>`).join('')}</div>`;
}
function table(headers, rows) {
  return `<div class="scroll-table"><table><thead><tr>${headers.map(h=>`<th scope="col">${esc(h)}</th>`).join('')}</tr></thead><tbody>${rows.join('')}</tbody></table></div>`;
}
function empty(text) {return `<p class="empty">${esc(text)}</p>`;}
export const mesaMeta = {
  title:'Mesa wildfire perimeter',
  question:'Did a published wildfire perimeter overlap at least one hectare of the Mesa study zone on March 29, 2026?',
  rules:'Count California wildfire perimeter overlap in the frozen study zone during the full UTC day. Incomplete archive coverage resolves Void.'
};
export function orderPrice(state, side, outcome) {
  return state.market.book[outcome][side==='buy'?'asks':'bids'][0]?.price;
}
export function marketView(state, screen, draft, chartMode, blotter) {
  const meta=screen==='mesa'?mesaMeta:state.meta;
  const isCommunity=screen==='event';
  const {market,account}=state, book=market.book[draft.outcome];
  const ref=draft.outcome==='yes'?market.lastPrice:100-market.lastPrice;
  const type=screen==='market'?'Los Angeles · Seeded scenario':screen==='mesa'?'San Bernardino County · Historical replay':'Community event';
  const status=market.status==='settled'?'Settled '+title(market.result):market.status==='closed'?'Trading closed':'Trading open';
  const metrics=[['Yes reference', cents(market.lastPrice),'accent'],[title(draft.outcome)+' bid',cents(book.bids[0]?.price),'green'],[title(draft.outcome)+' ask',cents(book.asks[0]?.price),'red']];
  return `<section data-screen="${screen}"><div class="section-line"><div class="breadcrumb"><a href="#events">Event markets</a><span>/</span>${esc(type)}</div>${pill(status,market.status==='open'?'open':'')}</div>
    <div class="instrument"><div><h1>${esc(screen==='market'?'Los Angeles wildfire market':meta.title)}</h1><p>${esc(meta.question)}</p></div><div class="metrics">${metrics.map(([k,v,c])=>`<div><span>${esc(k)}</span><b class="${c}">${v}</b></div>`).join('')}</div></div>
    <div class="terminal-grid">
      <section class="panel plot-panel"><div class="panel-head"><h2>Market chart</h2>${tabs([['depth','Depth'],['price','Price']],chartMode,'chart','Chart view')}</div>
      <div class="chart-key"><b>${title(draft.outcome)} ${chartMode==='depth'?'market depth':'execution prices'}</b>${chartMode==='depth'?'<span class="green">● Bids</span><span class="red">● Asks</span>':'<span>Recorded fills · UTC</span>'}</div>
      <lineholt-chart></lineholt-chart><div class="panel-foot"><span>${esc(isCommunity?'Shared paper book':screen==='market'?meta.creator:'Historical paper book')}</span><span>${chartMode==='depth'?'Cumulative shares':'Price per share'}</span></div></section>
      ${ladder(book,draft.outcome,ref,market.status==='open')}
      ${ticket(state,draft)}
      <section class="panel blotter"><div class="panel-head">${tabs([['orders',`Open orders (${state.orders.length})`],['positions','Positions'],['activity',isCommunity?'Trades':'Activity']],blotter,'blotter','Portfolio detail')}</div>
      ${blotter==='orders'?orders(state.orders):blotter==='positions'?positions(account):activity(state)}${blotter==='orders'?'':'<div id="personal-fills"></div>'}</section>
      <section class="panel account"><div class="panel-head"><h2>Paper account</h2><a class="text-link" href="#account">Portfolio</a></div>
      ${reviewRows([['Available',credits(account.available)],['Reserved',credits(account.reserved)],['Yes shares',number(account.positions.yes)],['No shares',number(account.positions.no)]])}</section>
    </div><div class="market-actions"><button type="button" class="secondary" data-act="rules">${isCommunity?'Rules & resolution':'Review settlement'}</button>
    <a href="#evidence" class="text-link">Mesa archive &amp; evidence</a>${screen==='market'&&market.status==='settled'?'<button class="text-link" data-act="reset">Reset Los Angeles scenario</button>':''}</div></section>`;
}
function ladder(book,outcome,ref,open){
  const bids=cumulative(book.bids,'bid'), asks=cumulative(book.asks,'ask');
  const max=Math.max(1,bids.at(-1)?.total||0,asks.at(-1)?.total||0);
  const rows=(levels,side)=>levels.map(l=>`<button type="button" class="book-row ${side}" data-act="level" data-side="${side==='bid'?'sell':'buy'}" data-price="${l.price}" aria-label="${side==='bid'?'Sell':'Buy'} ${title(outcome)} at ${l.price} cents, ${l.quantity} shares available"${open?'':' disabled'}><i style="width:${Math.round(100*l.total/max)}%"></i><b>${cents(l.price)}</b><span>${number(l.quantity)}</span><span>${number(l.total)}</span></button>`).join('');
  const gap=bids.length&&asks.length?asks[0].price - bids[0].price:null;
  return `<section class="panel book-panel"><div class="panel-head"><h2>Order book</h2>${pill(title(outcome))}</div><div class="book"><div class="book-label"><span>Price</span><span>Shares</span><span>Total</span></div>
    <h3 class="red">Asks</h3>${rows(asks.slice(0,5).reverse(),'ask')||empty('No asks')}<div class="spread"><b>${cents(ref)}</b><span>Spread ${cents(gap)}</span></div><h3 class="green">Bids</h3>${rows(bids.slice(0,5),'bid')||empty('No bids')}</div></section>`;
}
function ticket(state,d){
  const ready=state.market.status==='open';
  const outcomes=['yes','no'].map(o=>`<button type="button" class="outcome ${o}" data-act="outcome" data-value="${o}" aria-pressed="${o===d.outcome}">${title(o)} <b>${cents(orderPrice(state,d.side,o))}</b></button>`).join('');
  return `<aside class="panel ticket"><div class="panel-head"><h2>Order ticket</h2>${pill('Limit order')}</div>
    ${ready?`<form id="order-form" class="form-body">${tabs([['buy','Buy'],['sell','Sell']],d.side,'side','Order side')}
    <div><label class="form-label">Outcome</label><div class="field-pair" role="group" aria-label="Contract outcome">${outcomes}</div></div>
    <div class="field-pair"><label>Limit price (¢)<input id="price" name="price" type="number" min="1" max="99" step="1" required value="${esc(d.price)}"></label>
    <label>Shares<input id="quantity" name="quantity" type="number" min="1" max="10000" step="1" required value="${esc(d.quantity)}"></label></div>
    <dl class="data-list">${pair(d.side==='buy'?'Available balance':'Available shares',d.side==='buy'?credits(state.account.available):number(state.account.positions[d.outcome]-state.account.reservedPositions[d.outcome]))}<div><dt>${d.side==='buy'?'Maximum cost':'Minimum proceeds if filled'}</dt><dd id="order-total">—</dd></div></dl>
    <button class="primary" type="submit">Review ${d.side} order</button></form>`:`<div class="form-body"><h3>${state.market.result?'Settled '+esc(title(state.market.result)):'Trading closed'}</h3><button class="secondary" data-act="rules">View resolution</button></div>`}</aside>`;
}
function orders(items){
  if(!items.length)return empty('No resting orders.');
  return table(['Order','Limit','Remaining / placed','Action'],items.map(o=>`<tr><td>${title(o.side)} ${title(o.outcome)}</td><td>${cents(o.price)}</td><td>${number(o.remaining)} / ${number(o.quantity)}</td><td><button data-act="cancel" data-id="${o.id}" class="text-link">Cancel</button></td></tr>`));
}
function positions(a){
  return table(['Outcome','Owned','Reserved','Available'],['yes','no'].map(o=>`<tr><td>${pill(title(o),o)}</td><td>${number(a.positions[o])}</td><td>${number(a.reservedPositions[o])}</td><td>${number(a.positions[o]-a.reservedPositions[o])}</td></tr>`));
}
function activity(state){
  if(state.activity){
    if(!state.activity.length)return empty('No recorded activity.');
    return `<ul class="history">${state.activity.slice(0,20).map(item=>`<li><span>${esc(item.text)}</span><time>${esc(time(item.at))}</time></li>`).join('')}</ul>`;
  }
  if(!state.chart?.length)return empty('No executions yet.');
  return table(['UTC time','Yes price','Shares'],state.chart.slice(-25).reverse().map(p=>`<tr><td>${esc(time(p.at))}</td><td>${cents(p.price)}</td><td>${number(p.quantity)}</td></tr>`));
}
export function placementView(p){
  const pct=Math.round(p.filled/p.limit*100), own=p.bids.find(b=>b.own);
  return `<section data-screen="placement">${heading('Broker placement · California','Wildfire dwelling placement','Competing paper lines on a fictional $1 million annual dwelling request.')}
    <div class="placement-grid"><section class="panel capacity"><div class="panel-head"><h2>Placement capacity</h2>${pill(p.remaining?'Open for indications':'Fully indicated',p.remaining?'open':'yes')}</div><div class="capacity-body">
    <div class="capacity-amount">${dollars(p.filled)} <small>of ${dollars(p.limit)}</small></div>
    <div class="capacity-track" aria-label="${pct}% indicated">${p.bids.map((b,i)=>`<i class="c${i%3}" style="width:${100*b.amount/p.limit}%"></i>`).join('')}</div>
    <div class="bar-caption"><span>${pct}% indicated</span><strong>${dollars(p.remaining)} remaining</strong></div></div>
    <div class="panel-head inner-head"><h2>Desk allocations</h2></div>
    ${table(['Underwriting desk','Line','Annual rate','Premium'],p.bids.map((b,i)=>`<tr><td><i class="line-key c${i%3}"></i>${esc(b.desk)}${b.own?' (you)':''}</td><td data-label="Line">${dollars(b.amount)}</td><td data-label="Annual rate">${(b.rateBps/100).toFixed(2)}%</td><td data-label="Premium">${dollars(b.premium)}</td></tr>`))}
    <div class="premium"><span>Annual indicated premium</span><b>${dollars(p.premium)}</b></div></section>
    <aside class="panel"><div class="panel-head"><h2>Your desk bid</h2>${pill('Paper')}</div>
    <form class="form-body" id="bid-form"><label>Capacity offered ($)<input name="amount" type="number" min="1" max="300000" step="1" required value="${own?.amount??300000}"></label><label>Annual rate (%)<input name="rate" type="number" min="0.01" max="100" step="0.01" required value="${((own?.rateBps??350)/100).toFixed(2)}"></label>
    <dl class="data-list"><div><dt>Line premium</dt><dd id="line-premium">—</dd></div>${pair('Maximum line','$300,000')}</dl>
    <button type="submit" class="primary">${own?'Review updated bid':'Review desk bid'}</button>${own?'<button type="button" class="text-link" data-act="withdraw">Withdraw your bid</button>':''}</form></aside></div></section>`;
}
export function evidenceView(state, manifest){
  const settled=state.market.status==='settled';
  return `<section data-screen="evidence">${heading('Evidence archive · San Bernardino County','Mesa perimeter evidence','Apple Valley, California · Frozen WFIGS record · March 29, 2026')}
    <div class="evidence-grid"><section class="panel map-panel"><div class="panel-head"><h2>Archived fire perimeter</h2>${pill('Historical')}</div><lineholt-fire-map></lineholt-fire-map></section>
    <section class="panel"><div class="panel-head"><h2>Settlement record</h2>${pill('Archive: Void')}</div><div class="reading"><p>Did a published wildfire perimeter overlap at least one hectare of the frozen Mesa zone during the UTC day?</p>
    ${reviewRows([['Single-record overlap',manifest.singleRecordOverlapHa.toFixed(4)+' ha'],['Threshold',manifest.thresholdHa.toFixed(4)+' ha'],['Source-reported size','2.1 acres'],['Full-day archive','Incomplete']])}
    <p>The single polygon falls below the threshold. Missing observations leave the full-day result unproven, so the archive resolves <strong>Void</strong>.</p><p class="muted">This record applies to Mesa. Los Angeles is a separate training scenario.</p>
    <div class="button-row"><button class="primary" data-act="verify-archive">Verify archived files</button><a href="#mesa" class="text-link">Trade Mesa replay</a></div><p id="archive-status" role="status"></p></div></section>
    <section class="panel"><div class="panel-head"><h2>Source files</h2></div><div class="reading"><p>SHA-256 fingerprints cover the exact locally bundled bytes.</p><div class="files">
    ${[['perimeter.geojson','WFIGS perimeter',manifest.perimeterSha256],['zone.geojson','Frozen zone',manifest.zoneSha256]].map(([file,label,hash])=>`<div><a href="./geography/${file}" target="_blank" rel="noopener">${label}</a><code>${esc(hash)}</code></div>`).join('')}</div><div class="links"><a href="./geography/evidence.json" target="_blank" rel="noopener">Manifest</a><a href="./geography/receipt.json" target="_blank" rel="noopener">Source receipt</a><a href="./geography/sources.txt" target="_blank" rel="noopener">Geographic methods</a></div></div></section>
    <section class="panel"><div class="panel-head"><h2>Your Mesa replay</h2>${pill(settled?'Settled '+title(state.market.result):'Open')}</div><div class="reading"><p>Void pays 50¢ per Yes or No share and releases any resting orders in this Mesa account.</p>
    ${reviewRows([['Yes shares',number(state.account.positions.yes)],['No shares',number(state.account.positions.no)],['Available credits',credits(state.account.available)]])}
    ${settled?'':'<button class="secondary" data-act="scenario" data-result="void">Replay Void</button>'}</div></section></div></section>`;
}
export function catalogView(data){
  const builtins=[{href:'#market',category:'Seeded scenario',title:'Los Angeles wildfire rehearsal',detail:'Seed desk and personal paper wallet'},{href:'#mesa',category:'Historical replay',title:mesaMeta.title,detail:'San Bernardino County · March 29, 2026'}];
  // Past browser/cohort checks have clock-stamped titles from the two QA tools.
  // The creator and anyone with the direct URL can still visit those markets.
  const qaTitle=/^Mesa archive (?:QA \d{2}:\d{2}:\d{2}\.\d{3}|cohort check · \d{2}:\d{2}:\d{2}) UTC$/;
  const rooms=(data.events||[]).filter(m=>m.kind!=='practice'&&m.kind!=='featured'&&
    (m.isCreator||m.status!=='settled'||!qaTitle.test(m.title))).map(m=>({
    href:'#event/'+encodeURIComponent(m.id),
    category:m.title==='Los Angeles · M4.0 earthquake'&&m.question?.includes('November 30, 2026 UTC')?'USGS pilot':'Published event',
    title:m.title,detail:m.status==='settled'?'Settled '+title(m.result):m.status==='closed'?'Awaiting resolution':'Open for trading'
  }));
  return `<section data-screen="events">${heading('California · Event markets','Event catalog','Open a seeded replay or a locally published paper market.', '<a class="primary" href="#create">Create event</a>')}
    <div class="catalog">${[...builtins,...rooms].map(m=>`<a class="panel catalog-item" href="${esc(m.href)}"><span class="eyebrow">${esc(m.category)}</span><h2>${esc(m.title)}</h2><p>${esc(m.detail)}</p><span class="text-link">Open market</span></a>`).join('')}</div></section>`;
}
export function portfolioView(featured,mesa,community){
  const balance=a=>[['Available credits',credits(a.available)],['Reserved credits',credits(a.reserved)]];
  const desk=(label,href,state)=>`<section class="panel account"><div class="panel-head"><h2>${label}</h2><a class="text-link" href="${href}">Open desk</a></div>
    ${reviewRows([...balance(state.account),['Yes shares',number(state.account.positions.yes)],['No shares',number(state.account.positions.no)],['Open orders',number(state.orders.length)]])}</section>`;
  return `<section data-screen="account">${heading('Your session','Paper portfolio','The two rehearsals have separate balances. Published markets share one community wallet.')}
    <div class="portfolio-grid">${desk('Los Angeles rehearsal','#market',featured)}${desk('Mesa replay','#mesa',mesa)}
    <section class="panel account"><div class="panel-head"><h2>Community wallet</h2><a class="text-link" href="#events">Event catalog</a></div>
    ${reviewRows(balance(community.wallet))}${community.portfolio.length?community.portfolio.map(h=>`<div class="panel-head inner-head"><a class="text-link" href="#event/${encodeURIComponent(h.id)}">${esc(h.title)}</a></div>
    ${reviewRows([['Yes shares',number(h.positions.yes)],['No shares',number(h.positions.no)],['Open orders',number(h.openOrders)]])}`).join(''):empty('No community positions or open orders.')}</section></div></section>`;
}
export function createView(){
  const local=t=>new Date(t-new Date(t).getTimezoneOffset()*60000).toISOString().slice(0,16);
  const now=Date.now();
  return `<section data-screen="create">${heading('Paper event catalog','Create an event','Publish a Yes or No question to other reviewers on this local instance.')}
    <div class="create-grid"><section class="panel"><div class="panel-head"><h2>Market details</h2></div><form id="event-form" class="form-body">
    <label>Event title<input name="title" minlength="3" maxlength="80" required placeholder="California event name"></label>
    <label>Yes or No question<textarea name="question" rows="2" minlength="8" maxlength="200" required></textarea></label>
    <label>Resolution rules<textarea name="rules" rows="3" minlength="12" maxlength="800" required placeholder="Define Yes, No and Void."></textarea></label>
    <label>Evidence source<input name="source" type="text" value="/geography/evidence.json" maxlength="500" required></label>
    <label>Trading closes (your local time)<input name="closeAt" type="datetime-local" min="${local(now+60000)}" max="${local(now+5*86400000)}" value="${local(now+86400000)}" required></label>
    <button type="submit" class="primary">Review event</button></form></section><aside class="panel"><div class="panel-head"><h2>Publication rules</h2></div><div class="reading"><p>Choose a close within five days. The creator reviews the stated source and publishes the result after close.</p><p>The URL is recorded as a reference. The exchange works offline.</p></div></aside></div></section>`;
}
