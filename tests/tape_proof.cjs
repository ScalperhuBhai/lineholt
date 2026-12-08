// Exercise the exact browser verifier against ABI and Keccak vectors independently produced with Foundry.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const word=n=>BigInt(n).toString(16).padStart(64,'0');
const hash=n=>'0x'+word(n);
const address='0x'+'04'.repeat(20);
const leaf='0x72abce4ef4dc4875e1ea38e2eefdd3a135e9eea1a6f1bbfaa9fcf6d345944432';
const other='0xe2875f9ecf006208d187ff44f1e0285edc37a9b55ebdf2b3ac67005c8fdaa729';
const root='0x44b0661600e2f457ec4e9ae40476a4bbdda20f819ffa1454e4ca8fc1f9c91dd8';
const fillEvent='0xa5a91de43c6e55b9fabf0b54d82f06c699fc2109f671f122ac5119903be45405';
const batchEvent='0x43bf741a129a4d5b3ccc3872a7c2979c07b6e179bea6d6bccfc22d0ef6733f21';
const anchor={firstSeq:1,lastSeq:3,root,contract:address,chainId:31337,blockNumber:12,txHash:hash(45)};
const fill={marketId:hash(75),seq:3,fillId:hash(103),outcome:0,side:0,price:43,shares:3,makerTag:hash(31),takerTag:hash(32),signer:'0x'+'00'.repeat(20),orderDigest:hash(0),anchor};
const config={chainId:31337,contract:address};
const detail={config,fill,proof:[leaf,other],leaf};
const receipt={status:'0x1',transactionHash:anchor.txHash,blockNumber:'0xc',logs:[
  {address,topics:[fillEvent,fill.marketId,hash(3),fill.fillId],data:'0x'+[0,0,43,3,31,32,0,0].map(word).join('')},
  {address,topics:[batchEvent,fill.marketId],data:hash(1)+word(3)+root.slice(2)}
]};
(async()=>{
  const source=fs.readFileSync(path.join(__dirname,'../web/assets/proof.js'));
  const {hashBytes,leafHash,verifyReceipt}=await import('data:text/javascript;base64,'+source.toString('base64'));
  assert.equal(hashBytes(new Uint8Array()),'0xc5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470');
  assert.equal(leafHash(fill),leaf);
  assert.equal(verifyReceipt(detail,receipt,31337).root,root);
  assert.throws(()=>verifyReceipt({...detail,fill:{...fill,shares:4}},receipt,31337));
  assert.throws(()=>verifyReceipt({...detail,proof:[other,leaf]},receipt,31337));
  assert.throws(()=>verifyReceipt({...detail,proof:[]},receipt,31337));
  assert.throws(()=>verifyReceipt({...detail,proof:[leaf,other,other]},receipt,31337));
  assert.throws(()=>verifyReceipt(detail,{...receipt,logs:[receipt.logs[0]]},31337));
  assert.throws(()=>verifyReceipt(detail,{...receipt,status:'0x0'},31337));
  assert.throws(()=>verifyReceipt(detail,receipt,421614));
  console.log('Verified browser Keccak, three-leaf Merkle proof and independent receipt-field rejection cases.');
})().catch(e=>{console.error(e.message);process.exitCode=1;});
