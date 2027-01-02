#!/usr/bin/env bash
# Deploys the three contracts in dependency order and records their addresses.
# Usage: scripts/deploy.sh [network] [identity]
set -euo pipefail
cd "$(dirname "$0")/.."

NETWORK="${1:-testnet}"
SOURCE="${2:-levykeep-deployer}"
# Shortest vote allowed: five minutes for testnet demos, three days elsewhere.
if [ "$NETWORK" = testnet ]; then DEFAULT_VOTE=300; else DEFAULT_VOTE=259200; fi
# Time an owner has to stop a recovery: five minutes on testnet, 30 days elsewhere.
if [ "$NETWORK" = testnet ]; then DEFAULT_RECOVERY=300; else DEFAULT_RECOVERY=2592000; fi
MIN_VOTING_SECS="${MIN_VOTING_SECS:-$DEFAULT_VOTE}"
RECOVERY_SECS="${RECOVERY_SECS:-$DEFAULT_RECOVERY}"

deploy() {
  local wasm="$1"; shift
  stellar contract deploy --quiet --wasm "out/$wasm.wasm" \
    --source "$SOURCE" --network "$NETWORK" -- "$@"
}

stellar contract build --quiet --out-dir out
ADMIN="$(stellar keys address "$SOURCE")"
REGISTRY="$(deploy levykeep_registry --recovery_secs "$RECOVERY_SECS")"
FUND="$(deploy levykeep_fund --admin "$ADMIN" --registry "$REGISTRY")"
WORKS="$(deploy levykeep_works --registry "$REGISTRY" --fund "$FUND" --min_voting_secs "$MIN_VOTING_SECS")"
stellar contract invoke --quiet --id "$FUND" --source "$SOURCE" --network "$NETWORK" \
  -- set_works --works "$WORKS"
TOKEN="$(stellar contract id asset --asset native --network "$NETWORK")"

cat > "deployments/$NETWORK.json" <<JSON
{
  "network": "$NETWORK",
  "registry": "$REGISTRY",
  "fund": "$FUND",
  "works": "$WORKS",
  "nativeToken": "$TOKEN",
  "minVotingSecs": $MIN_VOTING_SECS,
  "recoverySecs": $RECOVERY_SECS
}
JSON
cat "deployments/$NETWORK.json"
