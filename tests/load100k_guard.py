"""Bind the fixed-port generator to one isolated paper database on the target."""
import argparse
import hashlib
import hmac
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import sqlite3
from urllib.parse import parse_qs, urlsplit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('database', type=Path)
    parser.add_argument('--run-id', required=True)
    args = parser.parse_args()
    token = os.environ['LINEHOLT_LOAD_TOKEN']
    if not re.fullmatch(r'[a-f0-9]{64}', token):
        parser.error('Expected a fresh 32-byte hex challenge key.')
    db = sqlite3.connect(args.database.resolve().as_uri() + '?mode=ro', uri=True)
    db.execute('PRAGMA query_only=ON')
    db.execute('SELECT id FROM sessions LIMIT 1').fetchone()

    class Guard(BaseHTTPRequestHandler):
        def do_GET(self):
            request = urlsplit(self.path)
            fields = parse_qs(request.query, keep_blank_values=True)
            run, nonce, session = (fields.get(k, [''])[0] for k in ('run', 'nonce', 'session'))
            if request.path != '/challenge' or run != args.run_id or not re.fullmatch('[a-f0-9]{16,128}', nonce):
                self.send_error(400)
                return
            if session:
                if not re.fullmatch('[a-f0-9]{64}', session) or not db.execute(
                    'SELECT 1 FROM sessions WHERE id=?', (bytes.fromhex(session),)
                ).fetchone():
                    self.send_error(403)
                    return
            payload = f'lineholt-load-v1|{run}|{nonce}|{session}'.encode()
            proof = hmac.new(bytes.fromhex(token), payload, hashlib.sha256).hexdigest()
            body = json.dumps({'scope': 'isolated-lineholt-docker', 'run': run, 'proof': proof}).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    HTTPServer(('localhost', 8081), Guard).serve_forever()


if __name__ == '__main__':
    main()
