"""Rebuild or verify the pinned local deployment and runtime bytecode using a Foundry artifact."""
import argparse
import json
from pathlib import Path

contracts = Path(__file__).resolve().parents[1]
cli = argparse.ArgumentParser(description=__doc__)
cli.add_argument('--check', action='store_true')
args = cli.parse_args()
obj = json.loads((contracts/'out/LineholtTradeTape.sol/LineholtTradeTape.json').read_bytes())
runtime = obj['deployedBytecode']
entries = [entry for locations in runtime['immutableReferences'].values() for entry in locations]
assert entries and all(e['length'] == 32 for e in entries)
artifact = {'compiler':'solc 0.8.24, Paris, optimizer 200','creation':obj['bytecode']['object'],
            'runtime':runtime['object'],'recorderOffsets':[e['start'] for e in entries]}
out = contracts/'tape/artifact.json'
content = json.dumps(artifact,indent=2)+'\n'
if args.check:
    if out.read_text() != content:
        raise SystemExit('Pinned TradeTape artifact differs from the build output')
else:
    out.write_text(content)
