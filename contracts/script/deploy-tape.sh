#!/usr/bin/env bash
set -euo pipefail
if [[ $# -lt 4 || $# -gt 5 || ! $1 =~ ^(31337|421614)$ || ! $2 =~ ^0x[[:xdigit:]]{40}$ || $2 =~ ^0x0{40}$ ]]; then
  echo "Usage: deploy-tape.sh CHAIN RECORDER (--keystore FILE | --account NAME) [--broadcast]" >&2
  exit 2
fi
[[ $3 == --account || $3 == --keystore ]] || exit 2
[[ $# == 4 || $5 == --broadcast ]] || exit 2
: "${ETH_RPC_URL:?Configure the operator RPC}"
cd "$(dirname "$0")/.."
[[ $(cast chain-id) == "$1" ]] || { echo "RPC chain mismatch" >&2; exit 1; }
flags=("$3" "$4")
if [[ $# == 5 ]]; then flags+=(--broadcast); fi
exec forge script script/DeployTape.s.sol:DeployTape --chain "$1" --rpc-url "$ETH_RPC_URL" "${flags[@]}" --sig 'run(uint256,address)' "$1" "$2"
