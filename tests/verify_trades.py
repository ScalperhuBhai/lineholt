#!/usr/bin/env python3
"""Independently check a Lineholt trade batch with Python and a read-only Ethereum RPC."""
import argparse
import json
import re
import sys
from pathlib import Path
from urllib.request import Request, urlopen

MASK = (1 << 64) - 1
ROT = (0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14)
ROUND = (
    0x1, 0x8082, 0x800000000000808A, 0x8000000080008000, 0x808B, 0x80000001,
    0x8000000080008081, 0x8000000000008009, 0x8A, 0x88, 0x80008009, 0x8000000A,
    0x8000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x800A, 0x800000008000000A,
    0x8000000080008081, 0x8000000000008080, 0x80000001, 0x8000000080008008,
)

def rot(x, count):
    return ((x << count) | (x >> (64 - count))) & MASK

def keccak(data):
    """Ethereum Keccak-256, including its pre-SHA3 domain padding."""
    state = [0] * 25
    padded = bytearray(data) + b'\x01' + bytearray((-len(data) - 1) % 136)
    padded[-1] |= 0x80
    for start in range(0, len(padded), 136):
        for i in range(17):
            offset = start + 8 * i
            state[i] ^= int.from_bytes(padded[offset:offset + 8], 'little')
        for rc in ROUND:
            col = [state[x] ^ state[x+5] ^ state[x+10] ^ state[x+15] ^ state[x+20] for x in range(5)]
            lanes = [0] * 25
            for i, a in enumerate(state):
                x, y = i % 5, i // 5
                a ^= col[(x-1) % 5] ^ rot(col[(x+1) % 5], 1)
                lanes[y + 5 * ((2*x + 3*y) % 5)] = rot(a, ROT[i])
            for i in range(25):
                row, x = i - i % 5, i % 5
                state[i] = lanes[i] ^ (~lanes[row+(x+1)%5] & lanes[row+(x+2)%5])
            state[0] ^= rc
    return b''.join(v.to_bytes(8, 'little') for v in state[:4])

def require(condition, message):
    if not condition:
        raise ValueError(message)

def encoded(value):
    return '0x' + value.hex()

def decode(value, size=None):
    require(isinstance(value, str) and re.fullmatch(r'0x(?:[0-9a-fA-F]{2})*', value), 'invalid hexadecimal data')
    raw = bytes.fromhex(value[2:])
    require(size is None or len(raw) == size, 'unexpected encoded length')
    return raw

def topic(signature):
    return keccak(signature.encode('ascii'))

def word(n):
    return n.to_bytes(32, 'big')

def number(raw):
    return int.from_bytes(raw, 'big')

def words(raw):
    require(len(raw) % 32 == 0, 'invalid word alignment')
    return [raw[i:i+32] for i in range(0, len(raw), 32)]

FILL = topic('Fill(bytes32,uint64,bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)')
BATCH = topic('Batch(bytes32,uint64,uint64,bytes32)')
RECORD = topic('recordBatch(bytes32,uint64,(bytes32,uint8,uint8,uint8,uint64,bytes32,bytes32,address,bytes32)[])')[:4]
RPCS = ('https://sepolia-rollup.arbitrum.io/rpc', 'https://arbitrum-sepolia-rpc.publicnode.com')

class Rpc:
    def __init__(self, url):
        self.url = url

    def __call__(self, method, args):
        body = json.dumps({'jsonrpc':'2.0', 'id':1, 'method':method, 'params':args}).encode()
        request = Request(self.url, data=body, headers={'Content-Type':'application/json', 'User-Agent':'Lineholt-Verifier/2'})
        with urlopen(request, timeout=20) as response:
            reply = json.load(response)
        if 'error' in reply:
            raise RuntimeError(f"{method}: {reply['error'].get('message', 'RPC error')}")
        return reply['result']

def find_tx(rpc, address, fill, first, last):
    end = last
    step = 2000
    while end >= first:
        start = max(first, end - step + 1)
        try:
            logs = rpc('eth_getLogs', [{'address':address, 'fromBlock':hex(start), 'toBlock':hex(end),
                                        'topics':[encoded(FILL), None, None, fill]}])
        except RuntimeError:
            if step <= 32:
                raise
            step //= 2
            continue
        if logs:
            require(len(logs) == 1 and not logs[0].get('removed'), 'unexpected fill lookup')
            return logs[0]['transactionHash']
        end = start - 1
    raise ValueError('fill ID absent from the selected block interval')

def root_of(leaves):
    while len(leaves) > 1:
        if len(leaves) % 2:
            leaves.append(leaves[-1])
        leaves = [keccak(b''.join(sorted(leaves[i:i+2]))) for i in range(0, len(leaves), 2)]
    return leaves[0]

def verify(rpc, chain, address, transaction, requested=None):
    require(int(rpc('eth_chainId', []), 16) == chain, 'RPC chain mismatch')
    receipt = rpc('eth_getTransactionReceipt', [transaction])
    require(receipt and receipt['status'] == '0x1', 'receipt missing or reverted')
    tx = rpc('eth_getTransactionByHash', [transaction])
    block = rpc('eth_getBlockByNumber', [receipt['blockNumber'], False])
    require(tx and block and block['hash'] == receipt['blockHash'] == tx['blockHash'], 'block is not canonical')
    require(tx['hash'] == receipt['transactionHash'] == transaction and transaction in block['transactions'], 'transaction inclusion mismatch')
    require(tx['to'].lower() == receipt['to'].lower() == address and int(tx['value'], 16) == 0, 'wrong destination or value')
    caller = rpc('eth_call', [{'to':address, 'data':encoded(topic('recorder()')[:4])}, 'latest'])
    require(decode(caller, 32)[12:] == decode(tx['from'], 20), 'unexpected recorder')
    data = decode(tx['input'])
    require(data[:4] == RECORD, 'unexpected contract method')
    args = words(data[4:])
    require(len(args) >= 4 and number(args[2]) == 96, 'unexpected ABI layout')
    market, first, count = args[0], number(args[1]), number(args[3])
    require(any(market) and 1 <= count <= 50 and 1 <= first <= first+count-1 < 2**64, 'invalid batch range')
    require(len(args) == 4 + 9*count, 'calldata length mismatch')
    logs = [entry for entry in receipt['logs'] if entry['address'].lower() == address]
    require(len(logs) == count+1, 'unexpected event count')
    leaves, fills, seen = [], [], set()
    for index, entry in enumerate(logs[:-1]):
        vals = args[4+9*index:13+9*index]
        fill, outcome, side, price, shares, maker, taker, signer, digest = vals
        seq = first+index
        require(not entry.get('removed') and [decode(t, 32) for t in entry['topics']] == [FILL,market,word(seq),fill], 'fill topics mismatch')
        require(words(decode(entry['data'])) == vals[1:], 'fill fields disagree with calldata')
        require(any(fill) and fill not in seen and any(maker) and any(taker), 'invalid fill ID or participant tag')
        require(number(outcome) <= 1 and number(side) <= 1 and 1 <= number(price) <= 99 and 0 < number(shares) < 2**64, 'invalid execution')
        require(not any(signer[:12]) and bool(any(signer)) == bool(any(digest)), 'invalid attribution')
        seen.add(fill)
        leaves.append(keccak(market + word(seq) + b''.join(vals)))
        fills.append({'seq':seq, 'fillId':encoded(fill), 'outcome':('YES','NO')[number(outcome)],
                      'side':('BUY','SELL')[number(side)], 'price':number(price), 'shares':number(shares),
                      'makerTag':encoded(maker), 'takerTag':encoded(taker), 'signer':encoded(signer[12:]), 'orderDigest':encoded(digest)})
    root = root_of(leaves)
    batch = logs[-1]
    require(not batch.get('removed') and [decode(t, 32) for t in batch['topics']] == [BATCH,market], 'batch topics mismatch')
    require(words(decode(batch['data'])) == [word(first),word(first+count-1),root], 'batch sequence or Merkle root mismatch')
    if requested:
        require(decode(requested, 32) in seen, 'requested fill missing from batch')
    return {'chainId':chain, 'contract':address, 'txHash':transaction, 'blockNumber':int(receipt['blockNumber'],16),
            'blockHash':block['hash'], 'marketId':encoded(market), 'firstSeq':first, 'lastSeq':first+count-1,
            'root':encoded(root), 'fills':fills}

def verify_order(rpc, result, witness):
    """Use the EVM recovery precompile to verify a detached EIP-712 signature."""
    market = decode(result['marketId'], 32)
    chain, address = result['chainId'], result['contract']
    fill = next((f for f in result['fills'] if f['fillId'] == witness['fillId']), None)
    require(fill is not None, 'order witness belongs to a different batch')
    order = witness['order']
    require(order['contract'].lower() == address and order['chainId'] == chain and
            decode(order['marketId'], 32) == market, 'order domain or market mismatch')
    domain = keccak(topic('EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)') +
                    topic('Lineholt') + topic('1') + word(chain) + decode(address, 20).rjust(32, b'\0'))
    fields = ('outcome','side','price','shares','nonce','expiry')
    values = [int(str(order[k]), 0) for k in fields]
    digest = keccak(b'\x19\x01' + domain + keccak(
        topic('Order(bytes32 marketId,uint8 outcome,uint8 side,uint8 price,uint64 shares,uint256 nonce,uint64 expiry)') +
        market + b''.join(word(v) for v in values)))
    require(encoded(digest) == fill['orderDigest'] == order['digest'].lower(), 'typed order digest mismatch')
    signature = decode(order['signature'],65)
    v = signature[64]
    if v < 2:
        v += 27
    require(v in (27,28), 'invalid signature recovery ID')
    recovered = rpc('eth_call', [{'to':encoded((1).to_bytes(20,'big')),
                                   'data':encoded(digest + word(v) + signature[:64])}, 'latest'])
    signer = decode(recovered,32)
    require(any(signer) and not any(signer[:12]) and
            encoded(signer[12:]) == order['signer'].lower() == fill['signer'], 'wallet signature mismatch')
    return {'fillId':fill['fillId'], 'signer':fill['signer'], 'orderDigest':encoded(digest),
            'orderPrice':values[2], 'orderShares':values[3], 'expiry':values[5]}

def main():
    p = argparse.ArgumentParser(description=__doc__)
    group = p.add_mutually_exclusive_group(required=True)
    group.add_argument('--tx', help='batch transaction hash')
    group.add_argument('--fill-id', help='indexed fill ID')
    p.add_argument('--witness', type=Path, help='optional detached wallet order to verify against its fill')
    p.add_argument('--rpc-url', help='read-only RPC, required for local Anvil')
    p.add_argument('--chain-id', type=int, choices=(421614,31337), default=421614)
    p.add_argument('--contract', help='expected TradeTape address, required for local Anvil')
    p.add_argument('--from-block', type=int, help='earliest block for fill lookup')
    p.add_argument('--to-block', type=int, help='latest block for fill lookup')
    args = p.parse_args()
    require(encoded(keccak(b'')) == '0xc5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470', 'hash self-test failed')
    manifest = Path(__file__).resolve().parents[1] / 'receipts/arbitrum-sepolia.json'
    tape = json.loads(manifest.read_text()).get('tradeTape', {}) if args.chain_id == 421614 else {}
    address = (args.contract or tape.get('contractAddress') or '').lower()
    decode(address, 20)
    lookup = encoded(decode(args.fill_id or args.tx, 32))
    if args.chain_id == 31337:
        require(args.rpc_url, 'supply a local RPC URL')
    errors = []
    for url in ([args.rpc_url] if args.rpc_url else RPCS):
        rpc = Rpc(url)
        try:
            require(int(rpc('eth_chainId', []), 16) == args.chain_id, 'RPC chain mismatch')
            transaction = lookup
            if args.fill_id:
                example = tape.get('exampleFill', {})
                if args.from_block is None and args.to_block is None and example.get('fillId') == lookup and tape.get('contractAddress','').lower() == address:
                    start = end = example['blockNumber']
                else:
                    start = args.from_block if args.from_block is not None else tape.get('deploymentBlock', 0)
                    end = args.to_block if args.to_block is not None else int(rpc('eth_blockNumber', []),16)
                require(0 <= start <= end, 'invalid lookup range')
                transaction = find_tx(rpc, address, lookup, start, end)
            result = verify(rpc, args.chain_id, address, transaction, lookup if args.fill_id else None)
            if args.witness:
                result['walletAuthorization'] = verify_order(rpc, result, json.loads(args.witness.read_text()))
            print(json.dumps(result, indent=2))
            return
        except (KeyError, ValueError, OSError, RuntimeError) as exc:
            errors.append(str(exc))
    raise ValueError(' / '.join(errors))

if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, RuntimeError) as exc:
        sys.exit(f'Verification failed: {exc}')
