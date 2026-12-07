"""Recompute both example receipt tuples; optionally compare them to Arbitrum Sepolia."""
import argparse
from datetime import datetime
import hashlib
import json
from pathlib import Path
import re
from urllib.request import Request, urlopen

from smoke import california_albers_area


ROOT = Path(__file__).resolve().parents[1]
OUTCOMES = {'yes': 0, 'no': 1, 'void': 2}
GEOGRAPHY = ['web/geography/' + name for name in (
    'evidence.json', 'receipt.json', 'zone.geojson', 'perimeter.geojson')]


def check(passed, reason):
    if not passed:
        raise ValueError(reason)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def verify_package(directory, case):
    mesa = case == 'mesa-archive'
    name = directory.name
    evidence_raw = (directory / 'evidence.json').read_bytes()
    evidence = json.loads(evidence_raw)
    files = evidence['filesSha256']
    observation = evidence['observation']
    expected_files = GEOGRAPHY if mesa else ['rules.json', 'zone-availability.json', 'perimeter-availability.json']
    check(set(files) == {'engine-settlement.json', *expected_files}, f'{name}: evidence file list')
    check(evidence['schema'] == 'lineholt.paper-receipt.v1' and evidence['case'] == case, f'{name}: schema/case')
    documents = {}
    for file, expected_sha in files.items():
        raw = ((ROOT if file in GEOGRAPHY else directory) / file).read_bytes()
        check(digest(raw) == expected_sha, f'{name}: hash mismatch in {file}')
        documents[file] = json.loads(raw)
    engine = documents['engine-settlement.json']
    outcome = evidence['outcome']
    check(outcome == ('void' if mesa else 'yes'), f'{name}: result')
    check(engine['market']['status'] == 'settled' and engine['market']['result'] == outcome,
          f'{name}: engine outcome')
    check(engine['orders'] == [] and engine['version'] == 3, f'{name}: settled engine state')
    before, after = observation['preSettlementAccount'], engine['account']
    check(before['positions'] == {'yes': 10, 'no': 0} and before['available'] == 999580, f'{name}: paper purchase')
    check(before['reserved'] == after['reserved'] == 0 and after['positions'] == {'yes': 0, 'no': 0},
          f'{name}: released paper position')
    check(after['available'] - before['available'] == (500 if mesa else 1000), f'{name}: paper payout')
    records = [entry for entry in engine['activity'] if entry['kind'] == 'settlement']
    check(len(records) == 1 and records[0]['id'] == engine['version'], f'{name}: settlement entry')
    when = records[0]['at']
    observed = datetime.fromisoformat(observation['observedAtUtc'].replace('Z', '+00:00')).timestamp()
    check(when == observation['settledAt'] and when <= observed, f'{name}: engine timestamp')
    request = observation['replayRequest']
    check(request['type'] == 'replay' and request['result'] == outcome and request['expectedVersion'] == 2,
          f'{name}: replay request')
    check(re.fullmatch('[a-f0-9]{32}', request['requestId']), f'{name}: public replay command ID')
    label = f"lineholt:paper:v1:{case}:{when}:{request['requestId']}"
    check(label == evidence['marketLabel'], f'{name}: settlement identity')
    if mesa:
        check(evidence['geometryPolicy'] == 'archived-geojson', 'Mesa geometry policy')
        archived = documents['web/geography/evidence.json']
        zone_ref, fire_ref = 'web/geography/zone.geojson', 'web/geography/perimeter.geojson'
        check(archived['zoneSha256'] == files[zone_ref] and archived['perimeterSha256'] == files[fire_ref],
              'Mesa source manifest fingerprints')
        check(documents['web/geography/receipt.json']['sha256'] == files[fire_ref], 'Mesa source receipt')
        zone = documents[zone_ref]['geometry']['coordinates'][0]
        fire = documents[fire_ref]['features'][0]['geometry']['coordinates'][0]
        xs, ys = zip(*zone)
        corners = {(x,y) for x in (min(xs),max(xs)) for y in (min(ys),max(ys))}
        check(set(map(tuple,zone)) == corners and zone[0] == zone[-1] and fire[0] == fire[-1], 'Mesa closed rings')
        check(all(a[0] == b[0] or a[1] == b[1] for a,b in zip(zone, zone[1:])), 'Mesa rectangular study zone')
        check(all(min(xs) < x < max(xs) and min(ys) < y < max(ys) for x,y in fire), 'Mesa polygon containment')
        area = california_albers_area(fire)
        check(abs(area - archived['singleRecordOverlapM2']) < .02 and area < archived['thresholdHa'] * 10000,
              'Mesa single-record area and threshold')
        check(archived['archiveWindowCoverage'] == 'incomplete' and archived['archiveDisposition'] == 'void',
              'Mesa full-window disposition')
    else:
        check(evidence['geometryPolicy'] == 'fictional-no-geometry', 'LA geometry policy')
        rules = documents['rules.json']
        check(rules == engine['meta'] and rules['id'] == case and rules['evidenceType'] == 'fictional scenario',
              'LA paper rule source')
        check(rules['scenarios'][outcome]['acres'] == 120 and 'At least 100 acres resolves Yes' in rules['rules'],
              'LA illustrative 120-acre result')
        zone_ref, fire_ref = 'zone-availability.json', 'perimeter-availability.json'
        for role, file in [('zone', zone_ref), ('perimeter', fire_ref)]:
            marker = documents[file]
            check(marker['schema'] == 'lineholt.geometry-availability.v1' and marker['market'] == case
                  and marker['role'] == role and marker['status'] == 'not-supplied', f'LA {role} availability')
    result = {'marketId':'0x' + digest(label.encode()), 'outcome':OUTCOMES[outcome],
              'zoneSha256':'0x' + files[zone_ref], 'perimeterSha256':'0x' + files[fire_ref],
              'evidenceSha256':'0x' + digest(evidence_raw), 'settledAt':when}
    check(result == json.loads((directory / 'parameters.json').read_bytes()), f'{name}: ABI parameters')
    return result


def rpc(url, method, parameters):
    request = Request(url, data=json.dumps({'jsonrpc':'2.0', 'id':1, 'method':method, 'params':parameters}).encode(),
                      headers={'Content-Type':'application/json', 'User-Agent':'LineholtReceiptVerifier/1.0'})
    with urlopen(request, timeout=20) as response:
        reply = json.load(response)
    if 'error' in reply:
        raise ValueError(f'{method} failed: {reply["error"].get("message", "RPC error")}')
    return reply['result']


def compare_chain(url, address, values):
    check(int(rpc(url, 'eth_chainId', []), 16) == 421614, 'Expected Arbitrum Sepolia chain ID 421614')
    # ABI selectors from `cast sig 'hasReceipt(bytes32)'` and `cast sig 'getReceipt(bytes32)'`.
    exists = rpc(url, 'eth_call', [{'to':address, 'data':'0xf4e98e0b' + values['marketId'][2:]}, 'latest'])
    check(exists == '0x' + format(1, '064x'), f'No receipt for {values["marketId"]}')
    returned = rpc(url, 'eth_call', [{'to':address, 'data':'0xfcecbb61' + values['marketId'][2:]}, 'latest'])
    expected = ''.join([format(values['outcome'], '064x'), values['zoneSha256'][2:], values['perimeterSha256'][2:],
                        values['evidenceSha256'][2:], format(values['settledAt'], '064x')])
    check(returned.lower() == '0x' + expected, f'Contract tuple differs for {values["marketId"]}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipts', type=Path, default=ROOT / 'receipts', help='root containing both sample packages')
    parser.add_argument('--rpc-url', help='optional Arbitrum Sepolia RPC for read-only comparison')
    parser.add_argument('--contract', help='receipt contract address to read with --rpc-url')
    args = parser.parse_args()
    if bool(args.rpc_url) != bool(args.contract):
        parser.error('Supply both --rpc-url and --contract for a chain comparison.')
    if args.contract and not re.fullmatch('0x[0-9A-Fa-f]{40}', args.contract):
        parser.error('Expected a 20-byte hex contract address.')
    for name, case in [('mesa-void', 'mesa-archive'), ('los-angeles-yes', 'la-wildfire')]:
        values = verify_package(args.receipts / name, case)
        print(name, 'local bytes, paper settlement and ABI parameters match:', values['marketId'])
        if args.rpc_url:
            compare_chain(args.rpc_url, args.contract, values)
            print(name, 'matches the Arbitrum Sepolia contract at', args.contract)


if __name__ == '__main__':
    main()
