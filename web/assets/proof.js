const U64 = (1n << 64n) - 1n;
const rounds = '1 8082 800000000000808a 8000000080008000 808b 80000001 8000000080008081 8000000000008009 8a 88 80008009 8000000a 8000808b 800000000000008b 8000000000008089 8000000000008003 8000000000008002 8000000000000080 800a 800000008000000a 8000000080008081 8000000000008080 80000001 8000000080008008'.split(' ').map(n => BigInt('0x' + n));
const rotations = [0,1,62,28,27,36,44,6,55,20,3,10,43,25,39,41,45,15,21,8,18,2,61,56,14];
const rotate = (n, bits) => ((n << BigInt(bits)) | (n >> BigInt(64 - bits))) & U64;

function permute(a) {
  for (const constant of rounds) {
    const c = [], b = [];
    for (let x=0;x<5;x++) c[x] = a[x] ^ a[x+5] ^ a[x+10] ^ a[x+15] ^ a[x+20];
    for (let x=0;x<5;x++) {
      const d = c[(x+4)%5] ^ rotate(c[(x+1)%5],1);
      for (let y=0;y<5;y++) {
        const lane = x+5*y;
        b[y+5*((2*x+3*y)%5)] = rotate(a[lane]^d,rotations[lane]);
      }
    }
    for (let y=0;y<5;y++) for (let x=0;x<5;x++) {
      const i=5*y;
      a[i+x]=b[i+x]^((~b[i+(x+1)%5])&b[i+(x+2)%5]);
    }
    a[0] ^= constant;
  }
}
function check(ok, message) { if (!ok) throw new Error(message); }
export function hashBytes(bytes) {
  // Ethereum Keccak-256 uses a 136-byte rate and the original Keccak suffix.
  const data = new Uint8Array(Math.ceil((bytes.length+1)/136)*136);
  data.set(bytes); data[bytes.length] = 1; data[data.length-1] |= 128;
  const state = Array(25).fill(0n);
  for (let offset=0;offset<data.length;offset+=136) {
    for (let i=0;i<136;i++) state[i>>3] ^= BigInt(data[offset+i]) << BigInt((i%8)*8);
    permute(state);
  }
  let hex='0x';
  for (let i=0;i<32;i++) hex+=Number((state[i>>3] >> BigInt((i%8)*8)) & 255n).toString(16).padStart(2,'0');
  return hex;
}
const hashText = s => hashBytes(new TextEncoder().encode(s));
function hashHex(hex) {
  check(/^(?:[a-f0-9]{2})+$/.test(hex),'Invalid bytes in proof.');
  return hashBytes(Uint8Array.from(hex.match(/../g), n=>parseInt(n,16)));
}
export const isHash = h => typeof h==='string' && /^0x[a-f0-9]{64}$/i.test(h);
export const isAddress = h => typeof h==='string' && /^0x[a-f0-9]{40}$/i.test(h);
const same = (a,b) => typeof a==='string' && typeof b==='string' && a.toLowerCase()===b.toLowerCase();
function word(value, type='uint') {
  if (type==='bytes32') { check(isHash(value),'Invalid commitment.');return value.slice(2).toLowerCase(); }
  if (type==='address') { check(isAddress(value),'Invalid signer address.');return value.slice(2).toLowerCase().padStart(64,'0'); }
  check((typeof value==='number' && Number.isSafeInteger(value)) || (typeof value==='string' && /^\d+$/.test(value)), 'Invalid event number.');
  const number=BigInt(value);
  check(number>=0n && number<=U64, 'Event integer out of range.');
  return number.toString(16).padStart(64,'0');
}
const fillTopic=hashText('Fill(bytes32,uint64,bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)');
const batchTopic=hashText('Batch(bytes32,uint64,uint64,bytes32)');
function eventWords(fill) {
  return [word(fill.marketId,'bytes32'),word(fill.seq),word(fill.fillId,'bytes32'),word(fill.outcome),word(fill.side),
    word(fill.price),word(fill.shares),word(fill.makerTag,'bytes32'),word(fill.takerTag,'bytes32'),
    word(fill.signer,'address'),word(fill.orderDigest,'bytes32')];
}
export const leafHash = fill => hashHex(eventWords(fill).join(''));
const parent = (a,b) => hashHex([a.slice(2).toLowerCase(), b.slice(2).toLowerCase()].sort().join(''));
function branchRoot(leaf,proof,seq,first,last) {
  let index=BigInt(seq)-BigInt(first),width=BigInt(last)-BigInt(first)+1n;
  check(index>=0n && index<width && Array.isArray(proof), 'Fill is outside this batch.');
  for (const neighbor of proof) {
    check(width>1n && isHash(neighbor), 'Invalid proof length or sibling.');
    if (index%2n===0n && index+1n===width) check(same(leaf,neighbor),'Odd leaf was not duplicated.');
    leaf=parent(leaf,neighbor);index/=2n;width=(width+1n)/2n;
  }
  check(width===1n,'Incomplete Merkle path.');
  return leaf;
}

export function verifyReceipt(detail,receipt,chainId) {
  const {fill,config,proof,leaf}=detail, a=fill.anchor;
  check(a && Number(chainId)===Number(a.chainId) && Number(chainId)===Number(config.chainId),'Chain ID differs from the recorded chain.');
  check(isAddress(config.contract) && same(config.contract,a.contract),'Wrong tape contract.');
  check(receipt && BigInt(receipt.status)===1n && same(receipt.transactionHash,a.txHash) &&
        BigInt(receipt.blockNumber)===BigInt(a.blockNumber), 'Successful transaction receipt or block does not match.');
  const logs=receipt.logs.filter(log=>same(log.address,config.contract) && !log.removed);
  const fillWords=eventWords(fill);
  const issued=logs.filter(l=>same(l.topics?.[0],fillTopic) && l.topics.length===4 &&
    same(l.topics[1],fill.marketId) && same(l.topics[2],'0x'+fillWords[1]) && same(l.topics[3],fill.fillId));
  check(issued.length===1 && same(issued[0].data,'0x'+fillWords.slice(3).join('')), 'On-chain fill fields differ from this execution.');
  const batches=logs.filter(l=>same(l.topics?.[0],batchTopic) && l.topics.length===2 && same(l.topics[1],fill.marketId) &&
    same(l.data,'0x'+word(a.firstSeq)+word(a.lastSeq)+word(a.root,'bytes32')));
  check(batches.length===1, 'The batch event or its sequence range differs from the receipt.');
  const computedLeaf=leafHash(fill);
  check(same(computedLeaf,leaf), 'Fill leaf differs from the local record.');
  const computedRoot=branchRoot(computedLeaf,proof,fill.seq,a.firstSeq,a.lastSeq);
  check(same(computedRoot,a.root), 'Merkle path differs from the root in the receipt.');
  return {root:computedRoot, leaf:computedLeaf, siblings:proof.length, block:a.blockNumber};
}
