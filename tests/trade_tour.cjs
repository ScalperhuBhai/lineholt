// Run from the checkout with Playwright Chromium installed. Recording also needs ffmpeg and ffprobe.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {spawnSync} = require('node:child_process');
const {chromium} = require('playwright');

const mode=process.env.LINEHOLT_TOUR_MODE||'offline';
const base=new URL(process.env.LINEHOLT_URL||'http://localhost:8080/terminal/');
const output=path.resolve(process.env.LINEHOLT_ARTIFACTS||'artifacts/reviewer');
const record=process.env.LINEHOLT_RECORD==='1';
const notify=message=>console.log(message);
const sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const local=new Set(['localhost','[::1]',[127,0,0,1].join('.')]);
assert.ok(['offline','local','sepolia'].includes(mode),'Unknown tour mode');
assert.ok(mode==='sepolia'?base.protocol==='https:':local.has(base.hostname),'Use a loopback Docker target for local tours and HTTPS for Sepolia');
assert.ok(!record||mode==='local','Record from the local chain profile');

function url(screen) {const dest=new URL(base);dest.hash=screen;return dest.href;}
const site=relative=>new URL(/\/terminal\/(?:index\.html)?$/.test(base.pathname)?'../'+relative:'./'+relative,base).href;
const apiPath=route=>new URL(/\/terminal\/(?:index\.html)?$/.test(base.pathname)?'../api/'+route:'./api/'+route,base).href;
async function json(page, route) {
  const res=await page.request.get(apiPath(route));
  assert.equal(res.status(),200,route);
  return res.json();
}
async function signer(context) {
  const {Wallet,TypedDataEncoder}=require('ethers');
  const wallet=Wallet.createRandom();
  let signed;
  await context.exposeBinding('lineholtTourWallet',async({frame},request)=>{
    assert.equal(new URL(frame.url()).origin,base.origin,'Wallet request origin changed');
    if(request.method==='eth_chainId')return '0x66eee';
    if(['eth_accounts','eth_requestAccounts'].includes(request.method))return [wallet.address];
    assert.equal(request.method,'eth_signTypedData_v4');
    assert.equal(String(request.params[0]).toLowerCase(),wallet.address.toLowerCase());
    const typed=JSON.parse(request.params[1]);
    assert.equal(typed.primaryType,'Order');assert.equal(typed.domain.name,'Lineholt');assert.equal(Number(typed.domain.chainId),421614);
    const types={...typed.types};delete types.EIP712Domain;
    signed=TypedDataEncoder.hash(typed.domain,types,typed.message);
    return wallet.signTypedData(typed.domain,types,typed.message);
  });
  await context.addInitScript(()=>Object.defineProperty(window,'ethereum',{value:{request:req=>window.lineholtTourWallet(req)}}));
  return {address:wallet.address,get digest(){return signed;}};
}

async function cursor(context) {
  await context.addInitScript(()=>{
    addEventListener('DOMContentLoaded',()=>{
      const pointer=document.createElement('div');
      pointer.dataset.tourCursor='1';
      pointer.setAttribute('aria-hidden','true');
      pointer.style.cssText='position:fixed;left:14px;top:14px;width:23px;height:31px;z-index:2147483647;pointer-events:none;filter:drop-shadow(0 2px 2px #0008)';
      pointer.innerHTML='<svg viewBox="0 0 24 32" width="23" height="31"><path d="M2 1v24l6-6 5 10 4-2-5-10 9-1z" fill="white" stroke="#181a17" stroke-width="1.6"/></svg>';
      const attach=()=>{const dialog=document.querySelector('dialog[open]');(dialog||document.body).appendChild(pointer);};
      attach();new MutationObserver(attach).observe(document.querySelector('dialog'),{attributes:true,attributeFilter:['open']});
      addEventListener('pointermove',e=>{pointer.style.left=e.clientX+'px';pointer.style.top=e.clientY+'px';},true);
    });
  });
}
async function press(page,locator,filming=false) {
  await locator.scrollIntoViewIfNeeded();
  if(filming){
    const box=await locator.boundingBox();assert.ok(box);
    await page.mouse.move(box.x+Math.min(box.width*.52,80),box.y+box.height*.52,{steps:14});
    await sleep(330);
  }
  await locator.click();
}
async function snap(page,name) {
  await page.screenshot({path:path.join(output,name+'.png'),animations:'disabled',caret:'hide'});
}
async function navCoverage(page) {
  const view=page.viewportSize();
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Page overflows viewport');
  const links=await page.locator('.navigation a').evaluateAll(nodes=>nodes.map(n=>({left:n.getBoundingClientRect().left,right:n.getBoundingClientRect().right,width:n.offsetWidth})));
  assert.equal(links.length,6);
  for(const link of links)assert.ok(link.left>=0&&link.right<=view.width&&link.width>0,'Clipped navigation item');
}
function spawn(command,args) {
  const res=spawnSync(command,args,{encoding:'utf8',maxBuffer:1024*1024});
  if(res.error||res.status!==0)throw new Error(command+' failed: '+(res.error?.message||res.stderr.slice(-1500)));
  return res.stdout.trim();
}
async function encode(video) {
  const source=await video.path();
  const duration=Number(spawn('ffprobe',['-v','error','-show_entries','format=duration','-of','csv=p=0',source]));
  assert.ok(duration>0);
  const target=35;
  const dest=path.join(output,'trade-tour.mp4');
  const ratio=target/duration;
  spawn('ffmpeg',['-hide_banner','-loglevel','error','-y','-i',source,'-an','-vf',`setpts=${ratio.toFixed(9)}*PTS,fps=25,pad=ceil(iw/2)*2:ceil(ih/2)*2`,'-c:v','libx264','-preset','veryfast','-crf','21','-pix_fmt','yuv420p','-movflags','+faststart',dest]);
  const finalSeconds=Number(spawn('ffprobe',['-v','error','-show_entries','format=duration','-of','csv=p=0',dest]));
  assert.ok(finalSeconds>=30&&finalSeconds<=45,'Demo clip outside requested duration');
  return {sourceSeconds:duration,outputSeconds:finalSeconds,playbackRate:duration/finalSeconds,file:'trade-tour.mp4'};
}
async function waitConfirmed(page,fillId) {
  const stop=Date.now()+Number(process.env.LINEHOLT_CONFIRM_TIMEOUT_MS||180000);
  while(Date.now()<stop){
    const detail=await json(page,'tape/'+fillId);
    if(detail.fill.status==='confirmed'&&detail.fill.anchor)return detail;
    if(/paused/.test(String(detail.config.status)))throw new Error('Chain publication paused: '+detail.config.status);
    await sleep(1500);
  }
  throw new Error('Timed out waiting for the specific matched fill to reach chain');
}
async function verify(page,detail,filming) {
  const id=detail.fill.fillId;
  const link=page.locator(`.fill-table [data-act="fill-detail"][data-fill-id="${id}"]`).first();
  if(await link.count())await press(page,link,filming);
  else await page.goto(url('tape/'+id));
  let button=page.getByRole('button',{name:'Verify this fill'});
  if(!await button.count()){
    const check=page.getByRole('button',{name:'Check status'});
    if(await check.count())await press(page,check,filming);
  }
  await button.waitFor();if(filming)await sleep(1200);
  await press(page,button,filming);
  await page.locator('#fill-proof-status[data-state="verified"]').waitFor({timeout:45000});
  const status=await page.locator('#fill-proof-status').innerText();
  assert.match(status,/Verified on chain/);
  return status;
}
async function desktop(browser) {
  const context=await browser.newContext({viewport:{width:1440,height:900},locale:'en-US',timezoneId:'UTC',reducedMotion:'reduce',
    serviceWorkers:'block',...(record?{recordVideo:{dir:path.join(output,'raw-video'),size:{width:1440,height:900}}}:{})});
  if(record)await cursor(context);
  const ephemeral=mode==='sepolia'?await signer(context):null;
  const page=await context.newPage();page.setDefaultTimeout(15000);
  const errors=watch(page);
  const video=page.video();
  let result;
  try{
    await page.goto(url('market'));await page.locator('#order-form').waitFor();
    await page.locator('#start-panel').waitFor();await navCoverage(page);
    const start=await json(page,'tape?mine=true&market=featured&limit=50');
    assert.equal(Number(start.config.chainId||0),{offline:0,local:31337,sepolia:421614}[mode],'Engine chain does not match requested runner mode');
    await snap(page,'desktop-start');if(record)await sleep(1800);
    await press(page,page.locator('[data-act="dismiss-start"]'),record);
    await page.reload();await page.locator('#order-form').waitFor();assert.equal(await page.locator('#start-panel').isVisible(),false);
    await page.locator('#quantity').fill('1');
    await page.locator('#price').fill('42');
    await press(page,page.locator('#order-form [type=submit]'),record);
    if(mode!=='offline'){
      const choice=page.locator('#wallet-choice');await choice.selectOption(mode==='local'?'dev':'wallet');
      if(mode==='local')await page.getByText(/Funded local development account on Anvil:/).waitFor();
    }else assert.equal(await page.locator('#wallet-choice').count(),0);
    if(record)await sleep(2500);
    const response=page.waitForResponse(r=>r.request().method()==='POST'&&r.url()===apiPath('featured/action'));
    await press(page,page.locator('dialog [data-act="confirm"]'),record);
    const res=await response;assert.equal(res.status(),200);await page.locator('dialog[open]').waitFor({state:'hidden'});
    const fills=await json(page,'tape?mine=true&market=featured&limit=50');
    const seen=new Set(start.fills.map(f=>f.fillId));
    const fill=fills.fills.find(f=>!seen.has(f.fillId)&&f.price===42&&f.shares===1);
    assert.ok(fill,'Expected a new one-share fill in this browser’s own account');
    if(mode!=='offline'){
      assert.ok(!/^0x0{40}$/i.test(fill.signer));
      if(ephemeral){assert.equal(fill.signer.toLowerCase(),ephemeral.address.toLowerCase());assert.equal(fill.orderDigest.toLowerCase(),ephemeral.digest);}
    }
    await page.locator('#personal-fills [data-fill-id]').first().waitFor();await snap(page,'desktop-position');
    await press(page,page.getByRole('button',{name:'Activity',exact:true}),record);
    await page.locator('#personal-fills [data-fill-id]').first().waitFor();
    if(record)await sleep(1500);
    await press(page,page.locator('[data-nav=tape]'),record);await page.locator('[data-screen=tape]').waitFor();
    await snap(page,'desktop-tape');
    if(mode==='offline'){
      assert.equal(fill.status,'offline');await press(page,page.locator(`button[data-fill-id="${fill.fillId}"]`).first());
      await page.getByText(/matched in offline mode/).waitFor();result={mode,fillId:fill.fillId,status:'offline'};
    }else{
      const detail=await waitConfirmed(page,fill.fillId);
      await press(page,page.getByRole('button',{name:'Refresh',exact:true}),record);
      await page.locator(`[data-screen=tape] tr[data-fill-id="${fill.fillId}"][data-state=confirmed]`).first().waitFor({timeout:3500}).catch(()=>{});
      const verified=await verify(page,detail,record);
      await snap(page,'desktop-verified');if(record)await sleep(2800);
      result={mode,fillId:fill.fillId,signer:fill.signer,orderDigest:fill.orderDigest,chainId:detail.fill.anchor.chainId,contract:detail.fill.anchor.contract,
        txHash:detail.fill.anchor.txHash,root:detail.fill.anchor.root,block:detail.fill.anchor.blockNumber,verified};
    }
    checkErrors(errors);
  }finally{await context.close();}
  if(record)result.video=await encode(video);
  return result;
}
function watch(page) {
  const errors={console:[],page:[]};
  page.on('pageerror',e=>errors.page.push(e.message));
  page.on('console',m=>{if(m.type()==='error')errors.console.push(m.text());});
  return errors;
}
// The landing links the terminal and the explorer. The explorer reads the chain this engine publishes to:
// local Anvil for the chain profile, otherwise the public Arbitrum Sepolia deployment.
async function explorer(browser,width,fillId) {
  const context=await browser.newContext({viewport:{width,height:width<500?780:900},isMobile:width<500,hasTouch:width<500,reducedMotion:'reduce',serviceWorkers:'block'});
  try {
    const page=await context.newPage();page.setDefaultTimeout(20000);const errors=watch(page);
    await page.goto(site(''));
    for(const href of ['./terminal/','./explorer/'])assert.ok(await page.locator(`a[href="${href}"]`).count(),'Landing lacks '+href);
    checkErrors(errors);
    await page.goto(site('explorer/'));
    const title=await page.locator('#page-title').innerText();
    assert.equal(title,mode==='local'?'Lineholt on local Anvil':'Lineholt on Arbitrum');
    if(mode==='offline'){
      await page.locator('#mode-note').waitFor();
      await page.locator('#sync').filter({hasText:/Chain checked|Chain data unavailable/}).waitFor({timeout:60000});
      const online=/Chain checked/.test(await page.locator('#sync').innerText());
      assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Explorer overflows viewport');
      if(online)checkErrors(errors);else assert.deepEqual(errors.page,[],'Page exceptions');
      return {width,explorer:online?'public Sepolia read':'offline (no network)',landing:'links checked'};
    }
    await page.locator('#sync').filter({hasText:/Chain checked/}).waitFor({timeout:60000});
    const button=page.locator(`#feed button[data-fill="${fillId}"]`);
    for(let i=0;i<20&&!await button.count();i++){await sleep(3000);await page.locator('#refresh').click();await page.locator('#refresh:not([disabled])').waitFor({timeout:60000});}
    await button.first().click();
    await page.locator('#proof-state').filter({hasText:/^Verified\./}).waitFor({timeout:45000});
    const proof=await page.locator('#proof-state').innerText();
    await page.locator('#close-proof').click();
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Explorer overflows viewport');
    await snap(page,'explorer-'+width);
    checkErrors(errors);
    return {width,explorer:'fill verified',proof,fills:await page.locator('#fill-count').innerText(),landing:'links checked'};
  }finally{await context.close();}
}
function checkErrors(errors){assert.deepEqual(errors.page,[],'Page exceptions');assert.deepEqual(errors.console,[],'Console errors');}
async function phone(browser,width,desktopResult) {
  const context=await browser.newContext({viewport:{width,height:844},isMobile:true,hasTouch:true,deviceScaleFactor:1,serviceWorkers:'block',reducedMotion:'reduce'});
  try {
    const page=await context.newPage();const errors=watch(page);
    await page.goto(url('market'));await page.locator('#order-form').waitFor();await navCoverage(page);
    await snap(page,'phone-'+width+'-start');
    await page.getByRole('link',{name:'Fill a $1M placement'}).click();await page.locator('#bid-form').waitFor();
    await page.locator('[data-nav=evidence]').click();await page.locator('[data-act=verify-archive]').click();await page.locator('#archive-status.verified').waitFor();
    await page.locator('[data-nav=events]').click();await page.locator('[data-screen=events]').waitFor();
    await page.locator('[data-nav=tape]').click();await page.locator('[data-screen=tape]').waitFor();await navCoverage(page);
    if(mode!=='offline'){
      const detail=await json(page,'tape/'+desktopResult.fillId);await verify(page,detail,false);
      await snap(page,'phone-'+width+'-verified');
    }else await snap(page,'phone-'+width+'-tape');
    checkErrors(errors);
    return {width,navigation:'all six links visible',proof:mode==='offline'?'local only':'verified',consoleErrors:0,pageErrors:0};
  }finally{await context.close();}
}
(async()=>{
  fs.mkdirSync(output,{recursive:true});
  const browser=await chromium.launch({headless:true,executablePath:process.env.LINEHOLT_CHROME||undefined});
  try{
    const result=await desktop(browser);result.phones=[];
    for(const width of [360,390]) result.phones.push(await phone(browser,width,result));
    result.explorer=[];
    for(const width of [1440,360]) result.explorer.push(await explorer(browser,width,result.fillId));
    fs.writeFileSync(path.join(output,'trade-tour.json'),JSON.stringify(result,null,2)+'\n');
    notify(JSON.stringify(result));
  }finally{await browser.close();}
})().catch(e=>{console.error(e.message);process.exitCode=1;});
