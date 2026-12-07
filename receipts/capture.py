"""Capture two new example settlements from a running local paper Docker instance."""
import argparse
import datetime as dt
import hashlib
from http.cookiejar import CookieJar
import json
from pathlib import Path
import subprocess
import time
from urllib.request import HTTPCookieProcessor, Request, build_opener
import uuid


def pretty(data):
    return (json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False) + '\n').encode()


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def capture(name, base, output, revision):
    output.mkdir()
    http = build_opener(HTTPCookieProcessor(CookieJar()))

    def request(path, body=None):
        req = Request(base + path, data=pretty(body) if body is not None else None,
                      headers={'Origin': base, 'Content-Type': 'application/json'})
        with http.open(req, timeout=10) as response:
            assert response.status == 200
            return response.read()

    mesa = name == 'mesa-void'
    outcome = 'void' if mesa else 'yes'
    state_path = '/api/state' if mesa else '/api/featured'
    action_path = '/api/action' if mesa else '/api/featured/action'
    request('/api/session', {})
    initial = json.loads(request(state_path))
    assert initial['version'] == 1 and initial['account']['available'] == 1_000_000
    buy = {'type': 'order', 'side': 'buy', 'outcome': 'yes', 'price': 42, 'quantity': 10,
           'requestId': uuid.uuid4().hex, 'expectedVersion': initial['version']}
    bought = json.loads(request(action_path, buy))
    assert bought['account']['positions']['yes'] == 10 and bought['account']['available'] == 999580
    replay = {'type': 'replay', 'result': outcome, 'requestId': uuid.uuid4().hex,
              'expectedVersion': bought['version']}
    started = int(time.time())
    result_raw = request(action_path, replay)
    response = json.loads(result_raw)
    persisted = json.loads(request(state_path))
    observed = dt.datetime.now(dt.timezone.utc)
    assert persisted == response and response['market']['status'] == 'settled'
    assert response['version'] == 3 and response['market']['result'] == outcome
    assert response['account']['positions'] == {'yes': 0, 'no': 0}
    assert response['account']['available'] == (1_000_080 if mesa else 1_000_580)
    settlement, = [entry for entry in response['activity'] if entry['kind'] == 'settlement']
    assert started <= settlement['at'] <= int(observed.timestamp())
    (output / 'engine-settlement.json').write_bytes(result_raw)
    capture_record = {'paperEngineCommit': revision, 'stateEndpoint': state_path, 'actionEndpoint': action_path,
                      'buyRequest': buy, 'replayRequest': replay, 'settledAt': settlement['at'],
                      'initialVersion': initial['version'], 'preSettlementAccount': bought['account'],
                      'confirmation': 'Subsequent GET returned the same decoded settlement response.',
                      'observedAtUtc': observed.isoformat(timespec='milliseconds').replace('+00:00','Z')}
    files = {'engine-settlement.json': sha(result_raw)}
    if mesa:
        for filename in ['zone.geojson', 'perimeter.geojson', 'evidence.json', 'receipt.json']:
            files['web/geography/' + filename] = sha(request('/geography/' + filename))
    else:
        rules = request('/api/featured/rules')
        assert json.loads(rules)['scenarios']['yes']['acres'] == 120
        (output / 'rules.json').write_bytes(rules)
        files['rules.json'] = sha(rules)
        for role in ['zone', 'perimeter']:
            marker = pretty({'schema':'lineholt.geometry-availability.v1', 'market':'la-wildfire',
                             'role':role, 'status':'not-supplied',
                             'meaning':'The fictional exercise specifies a scalar acreage and supplies no geometry for this role.'})
            filename = role + '-availability.json'
            (output / filename).write_bytes(marker)
            files[filename] = sha(marker)
    case = 'mesa-archive' if mesa else 'la-wildfire'
    label = f'lineholt:paper:v1:{case}:{settlement["at"]}:{replay["requestId"]}'
    evidence = {'schema':'lineholt.paper-receipt.v1', 'case':case, 'marketLabel':label, 'outcome':outcome,
                'geometryPolicy':'archived-geojson' if mesa else 'fictional-no-geometry',
                'filesSha256':files, 'observation':capture_record}
    raw = pretty(evidence)
    (output / 'evidence.json').write_bytes(raw)
    zone_file = 'web/geography/zone.geojson' if mesa else 'zone-availability.json'
    perimeter_file = 'web/geography/perimeter.geojson' if mesa else 'perimeter-availability.json'
    record = {'marketId':'0x' + sha(label.encode()), 'outcome':2 if mesa else 0,
              'zoneSha256':'0x' + files[zone_file], 'perimeterSha256':'0x' + files[perimeter_file],
              'evidenceSha256':'0x' + sha(raw), 'settledAt':settlement['at']}
    (output / 'parameters.json').write_bytes(pretty(record))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('directory', type=Path, help='a new, empty output directory')
    p.add_argument('--url', default='http://localhost:8080', help='local Docker origin')
    p.add_argument('--revision', help='source commit used to build the running Docker image; defaults to current HEAD')
    args = p.parse_args()
    args.directory.mkdir(exist_ok=False)
    revision = args.revision or subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    for name in ['mesa-void', 'los-angeles-yes']:
        capture(name, args.url.rstrip('/'), args.directory / name, revision)
        print('Captured', name)


if __name__ == '__main__':
    main()
