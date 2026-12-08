#!/usr/bin/env bash
set -euo pipefail
: "${ETH_RPC_URL:?Configure the local Anvil URL}"
[[ $(cast chain-id) == 31337 && $(cast rpc web3_clientVersion) == *[Aa]nvil* ]] || { echo 'Anvil 31337 required' >&2; exit 1; }
cd "$(dirname "$0")/.."
sender=$(cast rpc eth_accounts | python3 -c 'import json,sys; print(json.load(sys.stdin)[0])')
forge script script/CompareTapeGas.s.sol:CompareTapeGas --chain 31337 --rpc-url "$ETH_RPC_URL" \
  --unlocked --sender "$sender" --sig 'run(address)' "$sender" --broadcast --slow
python3 - <<'PY'
import json, os
from pathlib import Path
from urllib.request import Request,urlopen
saved=json.loads(Path('broadcast/CompareTapeGas.s.sol/31337/run-latest.json').read_text())
results={}
for tx in saved['transactions']:
    payload=tx.get('transaction',{})
    selector=(payload.get('input') or payload.get('data') or '')[:10]
    method={'0x7a4da8f3':'recordBatch','0xbfe71eec':'recordWithRecovery'}.get(selector,(tx.get('function') or '').split('(')[0])
    if method not in ('recordBatch','recordWithRecovery'):
        continue
    req={'jsonrpc':'2.0','id':1,'method':'eth_getTransactionReceipt','params':[tx['hash']]}
    with urlopen(Request(os.environ['ETH_RPC_URL'],json.dumps(req).encode(),{'Content-Type':'application/json'}),timeout=10) as response:
        r=json.load(response)['result']
    if int(r['status'],16)!=1 or r['transactionHash'].lower()!=tx['hash'].lower():
        raise SystemExit('missing successful canonical receipt')
    results[method]={'txHash':tx['hash'],'gasUsed':int(r['gasUsed'],16),'blockHash':r['blockHash']}
if sorted(results)!=['recordBatch','recordWithRecovery']:
    raise SystemExit('expected both comparison transactions')
print(json.dumps({'chainId':31337,'fills':10,'receipts':results},indent=2))
PY
