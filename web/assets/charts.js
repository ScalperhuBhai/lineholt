const format = n => new Intl.NumberFormat('en-US',{maximumFractionDigits:0}).format(n);
const utc = n => new Date(n*1000).toLocaleTimeString('en-US',{hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false,timeZone:'UTC'});
const cumulative = (levels,side) => {
  let total=0;
  return levels.map(level => ({...level,side,total:total+=level.quantity}));
};
export {cumulative};
const clockAxis = n => new Date(n*1000).toLocaleTimeString('en-US',{hour:'2-digit',minute:'2-digit',hour12:false,timeZone:'UTC'});

class MarketChart extends HTMLElement {
  connectedCallback() {
    this.innerHTML='<svg aria-hidden="true"></svg><span class="plot-popup" hidden></span><span class="sr-only" aria-live="polite"></span>';
    this.resize=new ResizeObserver(()=>this.draw());
    this.resize.observe(this);
    this.onpointermove=e=>this.pointAt(e);
    this.onpointerleave=()=>this.highlight(null);
    this.onclick=e=>{this.pointAt(e);this.select();};
    this.onkeydown=e=>{
      if (!this.points?.length) return;
      const current=this.current??Math.floor(this.points.length/2);
      const next={ArrowLeft:Math.max(0,current-1),ArrowRight:Math.min(this.points.length-1,current+1),Home:0,End:this.points.length-1};
      if (e.key in next) {e.preventDefault();this.highlight(next[e.key],true);}
      if (e.key==='Enter' && this.mode==='depth') {e.preventDefault();if(this.current==null)this.highlight(current,true);this.select();}
    };
    this.onblur=()=>this.highlight(null);
    this.draw();
  }
  disconnectedCallback() {this.resize?.disconnect();}
  setData(mode,book,chart,outcome,reference,open,practice=false) {
    Object.assign(this,{mode,book,chart:chart||[],outcome,reference,open,practice});
    this.setAttribute('role','group');
    this.setAttribute('tabindex','0');
    this.setAttribute('aria-label',mode==='depth'?(open?'Executable market depth. Use arrow keys to inspect a level. Enter selects its limit price.':'Closing order book. Use arrow keys to inspect a level.'):'Execution price chart. Use arrow keys to inspect recorded fills.');
    this.dataset.depthPlot = mode==='depth'?'true':'false';
    this.draw();
  }
  draw() {
    if (!this.mode || !this.isConnected) return;
    const svg=this.querySelector('svg');
    if (!svg) return;
    const w=this.clientWidth,h=this.clientHeight;
    if (w<30 || h<40) return;
    const hasVolume=this.mode==='price'&&this.practice&&this.chart.length>0;
    const left=42,right=w-(hasVolume?47:15),top=14,axis=h-27,bottom=axis-(hasVolume?40:0);
    const selected=this.current!=null?this.points?.[this.current]:null;
    const xGrid = Math.min(5,Math.max(2,Math.floor((right-left)/83)));
    let grid='',art='',dots=[],xText,yText,domain=[0,1],yDomain=[0,1];
    const sx=n=>left+(n-domain[0])/(domain[1]-domain[0])*(right-left);
    const sy=n=>bottom-(n-yDomain[0])/(yDomain[1]-yDomain[0])*(bottom-top);
    if (this.mode==='depth') {
      const bids=cumulative(this.book.bids,'bid'),asks=cumulative(this.book.asks,'ask');
      dots=[...bids,...asks].sort((a,b)=>a.price-b.price);
      const values=[...dots.map(p=>p.price),this.reference].filter(Number.isFinite);
      domain=[Math.max(0,Math.min(...values,99)-1),Math.min(100,Math.max(...values,1)+1)];
      if(domain[1]<=domain[0])domain=[0,100];
      const max=Math.max(1,...dots.map(p=>p.total)), unit=Math.pow(10,Math.max(0,Math.floor(Math.log10(max))-1))*5;
      yDomain=[0,Math.ceil(max/unit)*unit];
      for (const [levels,edge,side] of [[bids,left,'bid'],[asks,right,'ask']]) {
        if (!levels.length) continue;
        const first=levels[0];
        let stroke='M'+sx(first.price)+' '+bottom+'V'+sy(first.total);
        for(let i=1;i<levels.length;i++)stroke+='H'+sx(levels[i].price)+'V'+sy(levels[i].total);
        stroke+='H'+edge;
        art+='<path class="area '+side+'" d="'+stroke+'V'+bottom+'Z" fill="url(#fill-'+side+')" /><path class="curve '+side+'" d="'+stroke+'"/>';
      }
      if(Number.isFinite(this.reference))art+='<line class="reference-line" x1="'+sx(this.reference)+'" y1="'+top+'" x2="'+sx(this.reference)+'" y2="'+bottom+'"/>';
      dots=dots.map(p=>({...p,x:sx(p.price),y:sy(p.total),text:(p.side==='bid'?'Bid ':'Ask ')+p.price+'¢ · '+format(p.total)+' cumulative shares'}));
      xText=n=>Math.round(n)+'¢'; yText=format;
    } else {
      const points=this.chart.map(t=>({...t,price:this.outcome==='no'?100-t.price:t.price}));
      if(points.length){
        domain=[points[0].at,points.at(-1).at];
        if(domain[0]===domain[1])domain=[domain[0]-30,domain[1]+30];
        const vals=points.map(p=>p.price);
        yDomain=[Math.max(0,Math.min(...vals)-3),Math.min(100,Math.max(...vals)+3)];
        dots=points.map(p=>({...p,x:sx(p.at),y:sy(p.price),text:utc(p.at)+' UTC · '+p.price+'¢ · '+format(p.quantity)+' shares'}));
        let path='M'+dots[0].x+' '+dots[0].y;
        for(const dot of dots.slice(1))path+='H'+dot.x+'V'+dot.y;
        if(dots.length>1)art+='<path d="'+path+'V'+bottom+'H'+dots[0].x+'Z" fill="url(#fill-price)"/><path class="curve price" d="'+path+'"/>';
        const radius=dots.length>35?1.15:dots.length>10?1.9:3.3;
        for(const dot of dots)art+='<circle cx="'+dot.x+'" cy="'+dot.y+'" r="'+radius+'" class="trade-dot"/>';
        if(hasVolume){
          const end=dots.at(-1);
          art+='<line class="trade-guide" x1="'+left+'" y1="'+end.y+'" x2="'+right+'" y2="'+end.y+'"/><circle class="trade-last" cx="'+end.x+'" cy="'+end.y+'" r="3"/><rect class="price-flag" x="'+(right+4)+'" y="'+(end.y-8)+'" width="34" height="16" rx="2"/><text class="price-flag-text" x="'+(right+21)+'" y="'+(end.y+3)+'" text-anchor="middle">'+end.price+'¢</text>';
          const bins=new Map(),binWidth=Math.max(2,Math.min(7,(right-left)/Math.max(14,dots.length)));
          for(const p of dots){
            const x=Math.floor((p.x-left)/binWidth)*binWidth+left;
            bins.set(x,(bins.get(x)||0)+p.quantity);
          }
          const peak=Math.max(1,...bins.values());
          for(const [x,q] of bins){
            const size=Math.max(1,q/peak*25);
            art+='<rect class="trade-volume" x="'+x+'" y="'+(axis-size)+'" width="'+Math.max(1,binWidth-1)+'" height="'+size+'"/>';
          }
          art+='<text class="volume-label" x="'+(left-7)+'" y="'+(axis-5)+'" text-anchor="end">SH</text>';
        }
      } else {
        yDomain=[0,100];
        art='<text class="chart-empty" x="'+(w/2)+'" y="'+(h/2-4)+'" text-anchor="middle">No recorded executions yet</text><text class="chart-note" x="'+(w/2)+'" y="'+(h/2+16)+'" text-anchor="middle">The first fill adds a price to this chart.</text>';
      }
      xText=n=>points.length?(domain[1]-domain[0]<140?utc(n):clockAxis(n)):'';yText=n=>Math.round(n)+'¢';
    }
    for(let i=0;i<=4;i++){
      const val=yDomain[0]+(yDomain[1]-yDomain[0])*i/4,y=sy(val);
      grid+='<line x1="'+left+'" x2="'+right+'" y1="'+y+'" y2="'+y+'"/><text x="'+(left-7)+'" y="'+(y+4)+'" text-anchor="end">'+yText(val)+'</text>';
    }
    const seen=new Set();
    for(let i=0;i<=xGrid;i++){
      const n=domain[0]+(domain[1]-domain[0])*i/xGrid,x=sx(n),txt=xText(n);
      grid+='<line x1="'+x+'" x2="'+x+'" y1="'+top+'" y2="'+bottom+'"/>';
      if(!seen.has(txt))grid+='<text x="'+x+'" y="'+(axis+19)+'" text-anchor="'+(i===0?'start':i===xGrid?'end':'middle')+'">'+txt+'</text>';
      seen.add(txt);
    }
    const defs=['bid','ask','price'].map(s=>'<linearGradient id="fill-'+s+'" x1="0" x2="0" y1="0" y2="1"><stop class="'+s+'" offset="0" stop-opacity=".4"/><stop class="'+s+'" offset="1" stop-opacity=".045"/></linearGradient>').join('');
    svg.setAttribute('viewBox','0 0 '+w+' '+h);
    svg.innerHTML='<defs>'+defs+'</defs><g class="plot-grid">'+grid+'</g>'+art+'<g class="plot-cursor" hidden><line/><circle r="4"/></g>';
    this.points=dots;this.current=null;this.querySelector('.plot-popup').hidden=true;
    if(selected){
      let index=dots.findIndex(p=>this.mode==='depth'?p.side===selected.side&&p.price===selected.price:p.at===selected.at&&p.price===selected.price&&p.quantity===selected.quantity);
      if(index<0&&dots.length)index=dots.reduce((best,p,i)=>Math.abs(p.x-selected.x)<Math.abs(dots[best].x-selected.x)?i:best,0);
      if(index>=0)this.highlight(index);
    }
  }
  pointAt(e) {
    if(!this.points?.length)return;
    const box=this.getBoundingClientRect(),x=e.clientX-box.left,y=e.clientY-box.top;
    let best=0;
    for(let i=1;i<this.points.length;i++){
      const p=this.points[i],b=this.points[best],dx=Math.abs(p.x-x),bestDx=Math.abs(b.x-x);
      if(dx<bestDx||dx===bestDx&&Math.abs(p.y-y)<Math.abs(b.y-y))best=i;
    }
    this.highlight(best);
  }
  highlight(index,announce=false) {
    const g=this.querySelector('.plot-cursor'),pop=this.querySelector('.plot-popup');
    if(!g || !pop)return;
    this.current=index;
    g.toggleAttribute('hidden',index===null);pop.hidden=index===null;
    if(index===null)return;
    const p=this.points[index];
    const l=g.firstElementChild,c=g.lastElementChild;
    l.setAttribute('x1',p.x);l.setAttribute('x2',p.x);l.setAttribute('y1','14');l.setAttribute('y2',this.clientHeight-27);
    c.setAttribute('cx',p.x);c.setAttribute('cy',p.y);
    pop.textContent=p.text;
    pop.style.left=Math.max(4,Math.min(p.x-pop.offsetWidth/2,this.clientWidth-pop.offsetWidth-6))+'px';
    pop.style.top=Math.max(3,Math.min(p.y-pop.offsetHeight-8,this.clientHeight-53))+'px';
    if(announce)this.querySelector('.sr-only').textContent=p.text;
  }
  select() {
    const p=this.points?.[this.current];
    if (p && this.mode==='depth' && this.open)this.dispatchEvent(new CustomEvent('depth-level',{bubbles:true,detail:{side:p.side==='bid'?'sell':'buy',price:p.price}}));
  }
}
customElements.define('lineholt-chart',MarketChart);
