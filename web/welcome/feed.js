(() => {
  const get = id => document.getElementById(id);
  const board = document.querySelector('.quote-board');
  const svg = get('practice-chart');
  const message = get('feed-message');
  const ns = 'http://www.w3.org/2000/svg';
  const integer = new Intl.NumberFormat('en-US');
  const clock = new Intl.DateTimeFormat('en-US', {timeZone:'UTC', hourCycle:'h23', hour:'2-digit', minute:'2-digit', second:'2-digit'});
  const time = epoch => clock.format(epoch * 1000);
  const isPrice = price => Number.isInteger(price) && price >= 1 && price <= 99;
  const bidOrAsk = level => level && isPrice(level.price) && Number.isInteger(level.quantity) && level.quantity > 0;
  const utcStamp = new Intl.DateTimeFormat('en-GB', {
    timeZone:'UTC', day:'numeric', month:'short', hour:'2-digit', minute:'2-digit', hourCycle:'h23'
  });
  let active, next, latest, lastVersion;
  function text(id, value) {
    const node = get(id);
    if (node.textContent !== value) node.textContent = value;
  }
  function health(failed = false) {
    let state = 'unavailable', label = 'Feed unavailable';
    if (latest) {
      const closed = latest.serverTime >= latest.roundEndsAt;
      state = failed ? 'delayed' : closed ? 'closed' : 'live';
      label = failed ? 'Feed disconnected' : closed ? 'Round closed' : 'Round open';
      text('book-heading', closed ? 'Final Yes book snapshot' : 'Yes order book');
    }
    board.dataset.feedState = state;
    text('feed-health', label);
    text('feed-time', latest ? 'Book as of ' + utcStamp.format(latest.updatedAt * 1000) + ' UTC' : 'Waiting to reconnect');
    board.hidden = !latest;
    message.hidden = !!latest;
    if (!latest) message.textContent = 'The practice feed is unavailable.';
  }
  function element(tag, attrs) {
    const node = document.createElementNS(ns, tag);
    for (const [name, value] of Object.entries(attrs)) node.setAttribute(name, value);
    return node;
  }
  function drawChart(fills) {
    const points = fills.filter(fill => isPrice(fill.price) && Number.isFinite(fill.at) && fill.at > 0 && fill.quantity > 0).slice(-60);
    const change = get('price-change');
    const difference = points.length > 1 ? points.at(-1).price - points.at(-2).price : 0;
    change.dataset.direction = difference > 0 ? 'up' : difference < 0 ? 'down' : '';
    change.textContent = difference ? (difference > 0 ? '+' : '−') + Math.abs(difference) + '¢' : '';
    change.title = difference ? 'Change from the previous executed Yes price' : '';
    const empty = get('chart-empty');
    empty.hidden = !!points.length;
    svg.toggleAttribute('hidden', !points.length);
    text('fill-count', points.length + (points.length === 1 ? ' fill' : ' fills') + ' · ¢');
    if (!points.length) {
      text('chart-empty', 'No executions in this round yet.');
      text('chart-start', '—'); text('chart-end', '—');
      svg.replaceChildren(); svg.setAttribute('aria-label','No executions in this round yet');
      return;
    }
    const first = points[0], last = points[points.length - 1];
    const prices = points.map(p => p.price), low = Math.min(...prices), high = Math.max(...prices);
    const x = t => last.at === first.at ? 200 : 4 + (t - first.at) / (last.at - first.at) * 392;
    const y = price => high === low ? 43 : 76 - (price - low) / (high - low) * 65;
    const svgPoints = points.map(p => [x(p.at).toFixed(1),y(p.price).toFixed(1)]);
    const path = 'M' + svgPoints[0].join(' ') + svgPoints.slice(1).map(([px,py])=>'H'+px+'V'+py).join('');
    svg.setAttribute('aria-label',`${points.length} recorded Yes fills from ${time(first.at)} to ${time(last.at)} UTC. Low ${low} cents, high ${high} cents, last ${last.price} cents.`);
    const end = svgPoints.at(-1);
    const area = element('path',{d:path+'V86H'+svgPoints[0][0]+'Z', fill:'url(#quote-wash)'});
    const gradient = element('linearGradient',{id:'quote-wash',x1:'0',x2:'0',y1:'0',y2:'1'});
    gradient.append(element('stop',{offset:'0','stop-color':'var(--accent)','stop-opacity':'.23'}),element('stop',{offset:'1','stop-color':'var(--accent)','stop-opacity':'.015'}));
    const defs = element('defs',{}); defs.append(gradient);
    const grid = [12,43,75].map(y => element('line',{x1:0,x2:400,y1:y,y2:y,class:'tick','stroke-dasharray':'2 4'}));
    svg.replaceChildren(defs,...grid,area,element('path',{d:path,class:'quote-curve'}),element('circle',{cx:end[0],cy:end[1],r:2.4,class:'quote-point'}));
    text('chart-start', time(first.at)); text('chart-end', time(last.at) + ' UTC');
  }
  function drawBook(book) {
    const bids = book.bids.filter(bidOrAsk).slice(0,3), asks = book.asks.filter(bidOrAsk).slice(0,3);
    const nodes = [];
    for (let i = 0; i < Math.max(1, bids.length, asks.length); i++) {
      const row = document.createElement('tr');
      for (const level of [bids[i],asks[i]]) {
        const cell = document.createElement('td');
        if (level) {
          const price = document.createElement('strong'), size = document.createElement('span');
          price.textContent = level.price + '¢'; size.textContent = ' × ' + integer.format(level.quantity);
          cell.append(price,size);
        } else cell.textContent = '—';
        row.append(cell);
      }
      nodes.push(row);
    }
    get('book-rows').replaceChildren(...nodes);
  }
  async function poll() {
    clearTimeout(next);
    if (document.hidden || active) return;
    const controller = new AbortController();
    active = controller;
    const timeout = setTimeout(() => controller.abort(), 6500);
    try {
      const response = await fetch('./api/practice', {credentials:'omit',cache:'no-store',signal:controller.signal});
      if (!response.ok) throw new Error('Practice market unavailable');
      const data = await response.json();
      if (data.kind !== 'practice' || !Number.isFinite(data.updatedAt) || !Number.isFinite(data.serverTime) || !Number.isFinite(data.roundEndsAt) || !Array.isArray(data.chart) || !Array.isArray(data.book?.yes?.bids) || !Array.isArray(data.book.yes.asks)) throw new Error('Invalid market quote');
      const key = String(data.id) + '/' + data.version;
      if (key !== lastVersion) {
        text('last-price', data.chart.length && isPrice(data.lastPrice) ? data.lastPrice + '¢' : '—');
        drawChart(data.chart);
        drawBook(data.book.yes);
        lastVersion = key;
      }
      latest = data;
      health();
    } catch { if (!document.hidden) health(true); }
    finally {
      clearTimeout(timeout);
      active = null;
      if (!document.hidden) next = setTimeout(poll, 30000);
    }
  }
  message.hidden = false;
  message.textContent = 'Loading the practice book…';
  if (location.protocol === 'file:' || document.documentElement.hasAttribute('data-standalone')) {
    health(true);
    return;
  }
  document.addEventListener('visibilitychange', () => {
    clearTimeout(next);
    if (document.hidden) active?.abort();
    else poll();
  });
  addEventListener('pageshow', poll);
  addEventListener('online', poll);
  poll();
})();
