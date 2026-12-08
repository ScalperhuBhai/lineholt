"""ABI words, recorder commitments and independent receipt verification for LineholtTradeTape."""
from functools import lru_cache
import json
import os
from pathlib import Path
import re
import subprocess

FILL = '0xa5a91de43c6e55b9fabf0b54d82f06c699fc2109f671f122ac5119903be45405'
BATCH = '0x43bf741a129a4d5b3ccc3872a7c2979c07b6e179bea6d6bccfc22d0ef6733f21'
ZERO_ADDRESS = '0x' + '0'*40
ARTIFACT = json.loads(Path(__file__).with_name('artifact.json').read_text())


def require(value, message):
    if not value:
        raise ValueError(message)


def fixed(value, size):
    require(isinstance(value, str) and re.fullmatch('0x[0-9a-fA-F]{' + str(2*size) + '}', value), 'invalid ABI hex')
    return bytes.fromhex(value[2:])


def u(value, bits=256):
    require(type(value) is int and 0 <= value < (1 << bits), 'invalid ABI integer')
    return value.to_bytes(32, 'big')


def hx(raw):
    return '0x' + raw.hex()


@lru_cache(maxsize=4096)
def keccak(raw):
    proc = subprocess.run([os.getenv('TAPE_CAST', 'cast'), 'keccak', hx(raw)], capture_output=True, timeout=20)
    require(proc.returncode == 0, 'cast keccak failed')
    return fixed(proc.stdout.decode().strip(), 32)


def row_words(f):
    return (fixed(f['fill_id'],32), u(f['outcome'],8), u(f['side'],8), u(f['price'],8), u(f['shares'],64),
            fixed(f['maker_tag'],32), fixed(f['taker_tag'],32), fixed(f['signer'],20).rjust(32,b'\0'),
            fixed(f['order_digest'],32))


class Batch:
    def __init__(self, rows):
        require(1 <= len(rows) <= 50, 'batch size outside contract bounds')
        self.market, self.first = rows[0]['market_id'], rows[0]['seq']
        self.last = self.first + len(rows) - 1
        m = fixed(self.market,32)
        require(any(m), 'empty market identifier')
        words = []
        nodes = []
        seen = set()
        self.events = []
        for i, f in enumerate(rows):
            seq = self.first + i
            require(f['market_id'] == self.market and f['seq'] == seq and seq >= 1, 'local sequence gap')
            w = row_words(f)
            require(any(w[0]) and w[0] not in seen and f['outcome'] <= 1 and f['side'] <= 1
                    and 0 < f['price'] < 100 and f['shares'] > 0 and any(w[5]) and any(w[6])
                    and bool(any(w[7])) == bool(any(w[8])), 'invalid or duplicate outbox fill')
            seen.add(w[0])
            words.append(b''.join(w))
            nodes.append(keccak(m + u(seq,64) + words[-1]))
            self.events.append(([FILL,self.market,hx(u(seq,64)),hx(w[0])], hx(b''.join(w[1:]))))
        while len(nodes) > 1:
            if len(nodes) % 2:
                nodes.append(nodes[-1])
            nodes = [keccak(b''.join(sorted((nodes[i],nodes[i+1])))) for i in range(0,len(nodes),2)]
        self.root = hx(nodes[0])
        self.events.append(([BATCH,self.market],hx(u(self.first,64)+u(self.last,64)+nodes[0])))
        self.calldata = '0x7a4da8f3' + (m + u(self.first,64) + u(96) + u(len(rows)) + b''.join(words)).hex()

    def verify_receipt(self, receipt, contract):
        require(int(receipt['status'],16) == 1 and receipt['to'].lower() == contract, 'batch execution failed')
        logs = [(list(map(str.lower,l['topics'])),l['data'].lower()) for l in receipt['logs']
                if l['address'].lower() == contract and not l.get('removed')]
        require(logs == self.events, 'chain event fields, order or root differ from outbox')


def runtime(recorder):
    code = bytearray(fixed(ARTIFACT['runtime'],(len(ARTIFACT['runtime'])-2)//2))
    immutable = fixed(recorder,20).rjust(32,b'\0')
    for offset in ARTIFACT['recorderOffsets']:
        code[offset:offset+32] = immutable
    return hx(code)
