#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: script/deploy.sh RECORDER_ADDRESS (--account NAME | --keystore PATH) [--broadcast]" >&2
    exit 2
}
[[ $# -eq 3 || $# -eq 4 ]] || usage
recorder=$1
[[ $recorder =~ ^0x[[:xdigit:]]{40}$ && ! $recorder =~ ^0x0{40}$ ]] || usage
case "$2" in
    --account|--keystore) signer=("$2" "$3") ;;
    *) usage ;;
esac
[[ -n $3 ]] || usage
broadcast=()
if [[ $# -eq 4 ]]; then
    [[ $4 == --broadcast ]] || usage
    broadcast=(--broadcast)
fi

cd "$(dirname "$0")/.."
: "${ETH_RPC_URL:?Configure the Arbitrum Sepolia RPC in the environment}"
chain=$(cast chain-id)
if [[ $chain != 421614 ]]; then
    echo "Expected Arbitrum Sepolia chain 421614. The RPC reported $chain." >&2
    exit 1
fi
exec forge script script/DeployReceipts.s.sol:DeployReceipts \
    --rpc-url arbitrum_sepolia --chain 421614 \
    "${signer[@]}" "${broadcast[@]}" --sig 'run(address)' "$recorder"
