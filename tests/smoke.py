"""Exercise the reviewer tour through the running Docker app's HTTP API."""
import argparse
from copy import copy
import hashlib
from http.client import HTTPConnection, HTTPSConnection
from http.cookiejar import CookieJar
import json
import math
import os
from pathlib import Path
import subprocess
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPCookieProcessor, Request, build_opener
import uuid


class Client:
    def __init__(self, base, cookies=None):
        self.base = base.rstrip('/')
        address = urlsplit(self.base)
        self.origin = f'{address.scheme}://{address.netloc}'
        self.cookies = CookieJar()
        if cookies is not None:
            for cookie in cookies:
                self.cookies.set_cookie(copy(cookie))
        self.http = build_opener(HTTPCookieProcessor(self.cookies))

    def raw(self, route, body=None):
        payload = None if body is None else json.dumps(body).encode()
        request = Request(self.base + route, data=payload)
        if body is not None:
            request.add_header('Origin', self.origin)
            request.add_header('Content-Type', 'application/json')
        try:
            with self.http.open(request, timeout=10) as response:
                assert response.status == 200, (request.get_method(), route, response.status)
                return response.read()
        except HTTPError as error:
            raise AssertionError(f'{error.code} for {route}: {error.read().decode()[:300]}') from error

    def request(self, route, body=None):
        return json.loads(self.raw(route, body))

    def action(self, route, kind, **fields):
        return self.request(route, {'type': kind, 'requestId': uuid.uuid4().hex, **fields})


def pages(client):
    """The landing, terminal and chain explorer share one origin, as on the hosted site."""
    landing = client.raw('/').decode()
    assert './terminal/' in landing and './explorer/' in landing, 'landing links'
    assert 'data-nav="tape"' in client.raw('/terminal/').decode(), 'terminal'
    assert '<h1 id="page-title">Lineholt on Arbitrum</h1>' in client.raw('/explorer/').decode(), 'explorer'
    address = urlsplit(client.base)
    connection = (HTTPSConnection if address.scheme == 'https' else HTTPConnection)(address.netloc, timeout=10)
    connection.request('GET', address.path + '/explorer')
    reply = connection.getresponse()
    assert reply.status == 308 and reply.getheader('Location') == 'explorer/', ('explorer redirect', reply.status)
    connection.close()
    assert b'export function useLocal' in client.raw('/explorer/chain.js'), 'explorer local mode'


def account(state, available, reserved, yes, no=0):
    wallet = state['account']
    assert wallet['available'] == available, wallet
    assert wallet['reserved'] == reserved, wallet
    assert wallet['positions'] == {'yes': yes, 'no': no}, wallet


def archived_ring(client, path, digest):
    data = client.raw('/geography/' + path)
    assert hashlib.sha256(data).hexdigest() == digest, path
    feature = json.loads(data)
    if feature['type'] == 'FeatureCollection':
        assert len(feature['features']) == 1, path
        feature = feature['features'][0]
    assert feature['geometry']['type'] == 'Polygon', path
    rings = feature['geometry']['coordinates']
    assert len(rings) == 1 and len(rings[0]) >= 4 and rings[0][0] == rings[0][-1], path
    return rings[0]


def california_albers_area(ring):
    """Area in square metres using the fixture's EPSG:3310 Albers projection."""
    eccentricity = math.sqrt(2 / 298.257222101 - (1 / 298.257222101) ** 2)

    def q(latitude):
        sine = math.sin(latitude)
        es = eccentricity * sine
        return (1 - eccentricity**2) * (
            sine / (1 - es**2) - math.log((1 - es) / (1 + es)) / (2 * eccentricity)
        )

    def m2(latitude):
        return math.cos(latitude) ** 2 / (1 - (eccentricity * math.sin(latitude)) ** 2)

    low, high = map(math.radians, (34, 40.5))
    n = (m2(low) - m2(high)) / (q(high) - q(low))
    c = m2(low) + n * q(low)
    points = []
    for longitude, latitude in ring:
        theta = n * math.radians(longitude + 120)
        rho = 6378137 * math.sqrt(c - n * q(math.radians(latitude))) / n
        points.append((rho * math.sin(theta), -rho * math.cos(theta)))
    # Subtracting a common origin preserves area and avoids cancellation.
    x0, y0 = points[0]
    points = [(x - x0, y - y0) for x, y in points]
    return abs(math.fsum(x * next_y - next_x * y for (x, y), (next_x, next_y)
                         in zip(points, points[1:]))) / 2


def verify_evidence(client):
    evidence = client.request('/geography/evidence.json')
    receipt = client.request('/geography/receipt.json')
    assert receipt['sha256'] == evidence['perimeterSha256']
    zone = archived_ring(client, 'zone.geojson', evidence['zoneSha256'])
    fire = archived_ring(client, 'perimeter.geojson', evidence['perimeterSha256'])
    assert receipt['vertices_including_closure'] == len(fire)
    xs, ys = zip(*zone)
    corners = {(x, y) for x in (min(xs), max(xs)) for y in (min(ys), max(ys))}
    assert set(map(tuple, zone)) == corners
    assert all(a[0] == b[0] or a[1] == b[1] for a, b in zip(zone, zone[1:]))
    # All fire vertices lie inside this rectangular zone, so the full polygon is the overlap.
    assert all(min(xs) < x < max(xs) and min(ys) < y < max(ys) for x, y in fire)
    assert evidence['calculationCrs'] == 'EPSG:3310'
    overlap = california_albers_area(fire)
    assert math.isclose(overlap, evidence['singleRecordOverlapM2'], abs_tol=.02)
    assert overlap < evidence['thresholdHa'] * 10000
    assert evidence['singleRecordMeetsThreshold'] is False
    assert evidence['archiveWindowCoverage'] == 'incomplete'
    assert evidence['archiveDisposition'] == 'void'
    print(f'Archived perimeter and zone hashes verified. Overlap: {overlap:,.2f} square metres; full-window outcome: Void.')
    return evidence['archiveDisposition']


def trade_featured(client):
    route = '/api/featured/action'
    initial = client.request('/api/featured')
    account(initial, 1_000_000, 0, 0)
    buy = {'type': 'order', 'requestId': uuid.uuid4().hex, 'side': 'buy', 'outcome': 'yes',
           'price': 42, 'quantity': 85}
    matched = client.request(route, buy)
    account(matched, 1_000_000 - 85 * 42, 5 * 42, 80)
    assert len(matched['orders']) == 1 and matched['orders'][0]['remaining'] == 5
    retry = client.request(route, buy)
    assert (retry['version'], retry['orders'], retry['account']) == (
        matched['version'], matched['orders'], matched['account'])
    cancelled = client.action(route, 'cancel', orderId=matched['orders'][0]['id'])
    account(cancelled, 1_000_000 - 80 * 42, 0, 80)
    assert not cancelled['orders']
    sold = client.action(route, 'order', side='sell', outcome='yes', price=40, quantity=10)
    after_sale = 1_000_000 - 80 * 42 + 10 * 40
    account(sold, after_sale, 0, 70)
    settled = client.action(route, 'replay', result='yes')
    assert settled['market']['status'] == 'settled' and settled['market']['result'] == 'yes'
    account(settled, after_sale + 70 * 100, 0, 0)
    return settled


def place_and_settle_archive(client, outcome):
    route = '/api/action'
    before = client.request('/api/state')
    account(before, 1_000_000, 0, 0)
    assert before['placement']['filled'] == 700_000
    allocation = client.action(route, 'bid', amount=300_000, rateBps=350)['placement']
    assert (allocation['limit'], allocation['filled'], allocation['remaining'], allocation['premium']) == (
        1_000_000, 1_000_000, 0, 32_500)
    own = [bid for bid in allocation['bids'] if bid['own']]
    assert len(own) == 1 and own[0]['premium'] == 10_500
    client.action(route, 'order', side='buy', outcome='yes', price=42, quantity=10)
    bought = client.action(route, 'order', side='buy', outcome='no', price=60, quantity=3)
    cash = 1_000_000 - 10 * 42 - 3 * 60
    account(bought, cash, 0, 10, 3)
    settled = client.action(route, 'replay', result=outcome)
    account(settled, cash + 13 * 50, 0, 0)
    assert settled['market']['result'] == 'void' and settled['placement'] == allocation
    return settled


def create_event(client, observer):
    event = client.request('/api/events', {
        'requestId': uuid.uuid4().hex,
        'title': 'Mesa archive record ' + uuid.uuid4().hex[:8],
        'question': 'Is the saved wildfire polygon named MESA?',
        'rules': 'Yes if the archived polygon is named MESA, No for another name, Void if the archive is unavailable.',
        'source': '/geography/perimeter.geojson',
        'closeAt': int(time.time()) + 3600,
    })
    meta = event['meta']
    assert meta['isCreator'] and meta['status'] == 'open'
    listing = observer.request('/api/events')['events']
    other = next(item for item in listing if item['id'] == meta['id'])
    assert not other['isCreator'] and other['title'] == meta['title']
    return meta['id']


def wait_for_health(client):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        try:
            if client.request('/healthz').get('ok') is True:
                return
        except (AssertionError, OSError, URLError):
            pass
        time.sleep(1)
    raise RuntimeError(f'Health check did not pass at {client.base}/healthz')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--restart', action='store_true', help='restart the local compose stack to verify the named volume')
    args = parser.parse_args()
    base = os.environ.get('LINEHOLT_URL', 'http://localhost:8080')
    client, observer = Client(base), Client(base)
    wait_for_health(client)
    pages(client)
    first = client.request('/api/session', {})
    account(first, 1_000_000, 0, 0)
    observer.request('/api/session', {})
    cookie = next(cookie for cookie in client.cookies if cookie.name == 'lineholt_session')
    assert cookie.has_nonstandard_attr('HttpOnly')
    assert cookie.value != next(c.value for c in observer.cookies if c.name == cookie.name)
    featured = trade_featured(client)
    historical = place_and_settle_archive(client, verify_evidence(client))
    event_id = create_event(client, observer)
    account(observer.request('/api/featured'), 1_000_000, 0, 0)
    account(observer.request('/api/state'), 1_000_000, 0, 0)
    if args.restart:
        subprocess.run(['docker', 'compose', 'restart'], cwd=Path(__file__).resolve().parents[1], check=True)
    resumed = Client(base, client.cookies)
    wait_for_health(resumed)
    resumed.request('/api/session', {})
    for route, expected in [('/api/featured', featured), ('/api/state', historical)]:
        state = resumed.request(route)
        for key in ['version', 'orders', 'account', 'market']:
            assert state[key] == expected[key], (route, key)
    assert resumed.request('/api/state')['placement'] == historical['placement']
    assert resumed.request('/api/events/' + event_id)['meta']['isCreator'] is True
    print('Served the landing, terminal and chain explorer.')
    print('Passed partial fill, retry, cancellation, sale, both settlements, paper placement, event creation and session isolation.')
    print('Persistence verified after Docker restart.' if args.restart else 'Persistence verified in a new HTTP client.')


if __name__ == '__main__':
    main()
