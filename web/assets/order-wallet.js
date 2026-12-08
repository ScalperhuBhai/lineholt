import {devAvailable, hasNetwork, localAccount, networkName, signDev} from './tape.js';
import {hashBytes, isAddress, isHash} from './proof.js';

export function walletChoices(config) {
  if(!hasNetwork(config)||config.status==='disconnected')return '';
  return `<label class="wallet-choice">Order authorization<select id="wallet-choice"><option value="paper">Paper account</option>
    ${devAvailable(config)?'<option value="dev">Funded local development account</option>':''}
    <option value="wallet">My wallet · typed signature</option></select></label><p id="wallet-info" role="status">The paper account works without a wallet.</p>`;
}
export async function walletHint(config,mode) {
  if(mode==='dev')return `Funded local development account on Anvil: ${await localAccount(config)}. It signs only this paper order.`;
  if(mode==='wallet')return `Your wallet will sign the order terms on ${networkName(config.chainId)}. Signing costs no gas.`;
  return 'The paper account works without a wallet.';
}
function check(condition,message) {if(!condition)throw new Error(message);}
const domainFields=[['name','string'],['version','string'],['chainId','uint256'],['verifyingContract','address']];
const orderFields=[['marketId','bytes32'],['outcome','uint8'],['side','uint8'],['price','uint8'],['shares','uint64'],['nonce','uint256'],['expiry','uint64']];
const matches=(data,fields)=>Array.isArray(data)&&data.length===fields.length&&fields.every(([name,type],i)=>data[i]?.name===name&&data[i]?.type===type);
export async function authorizeOrder({mode,market,config,order,api}) {
  check(hasNetwork(config),'Chain signing is unavailable. Choose the paper account to continue offline.');
  const local=mode==='dev';
  const provider=window.ethereum;
  let signer;
  if(local)signer=await localAccount(config);
  else {
    check(provider&&typeof provider.request==='function','Connect a browser wallet, or choose the paper account.');
    const accounts=await provider.request({method:'eth_requestAccounts'});
    signer=accounts?.[0];
    check(isAddress(signer),'The wallet did not provide a signer address.');
    const actual=await provider.request({method:'eth_chainId'});
    check(Number(BigInt(actual))===Number(config.chainId),`Switch your wallet to ${networkName(config.chainId)} and retry.`);
  }
  const answer=await api('wallet/prepare',{market,signer,outcome:order.outcome,side:order.side,price:order.price,quantity:order.quantity});
  const d=answer.typedData,m=d?.message;
  const marketId=hashBytes(new TextEncoder().encode('lineholt:market:v1:'+market));
  check(isHash(answer.digest)&&d?.primaryType==='Order'&&d.domain?.name==='Lineholt'&&d.domain.version==='1'&&
    Number(d.domain.chainId)===Number(config.chainId)&&String(d.domain.verifyingContract).toLowerCase()===config.contract.toLowerCase()&&
    matches(d.types?.Order,orderFields)&&matches(d.types?.EIP712Domain,domainFields)&&isHash(m?.marketId)&&m.marketId.toLowerCase()===marketId&&
    Number(m.outcome)===(order.outcome==='yes'?0:1)&&Number(m.side)===(order.side==='buy'?0:1)&&
    Number(m.price)===order.price&&Number(m.shares)===order.quantity&&isHash(m.nonce)&&
    Number(m.expiry)>Math.floor(Date.now()/1000),'The wallet request does not match the reviewed paper order.');
  const signature=local?await signDev(config,signer,d):await provider.request({method:'eth_signTypedData_v4',params:[signer,JSON.stringify(d)]});
  check(/^0x[0-9a-f]{130}$/i.test(signature),'The wallet returned an invalid signature.');
  return {signer,nonce:m.nonce,expiry:m.expiry,signature};
}
