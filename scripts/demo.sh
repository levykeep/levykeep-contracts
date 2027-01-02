#!/usr/bin/env bash
# Runs the whole product flow on testnet and checks the balances at the end.
# It leaves behind one paid job, one open vote and one job with a quote in stages.
set -euo pipefail
cd "$(dirname "$0")/.."

NETWORK=testnet
DEPLOYMENT="deployments/$NETWORK.json"
field() { sed -n "s/.*\"$1\": \"\([^\"]*\)\".*/\1/p" "$DEPLOYMENT"; }
REGISTRY="$(field registry)"; FUND="$(field fund)"; WORKS="$(field works)"; TOKEN="$(field nativeToken)"

key() { echo "levykeep-demo-$1"; }
addr() { stellar keys address "$(key "$1")"; }
call() { # identity contract function args...
  local who="$1" id="$2"; shift 2
  stellar contract invoke --quiet --send yes --source "$(key "$who")" --id "$id" --network "$NETWORK" -- "$@" | tr -d '"' | sed '/^null$/d'
}
hash() { printf '%s' "$1" | sha256sum | cut -d' ' -f1; }
step() { echo "==> $*"; }

step "Funding demo accounts"
pids=()
for who in chair manager owner1 owner2 owner3 plumber1 plumber2; do
  stellar keys address "$(key "$who")" >/dev/null 2>&1 ||
    { stellar keys generate --quiet "$(key "$who")" --network "$NETWORK" --fund & pids+=($!); }
done
for pid in "${pids[@]}"; do wait "$pid"; done

step "Registering the estate"
ESTATE="$(call chair "$REGISTRY" create_estate --chair "$(addr chair)" --manager "$(addr manager)" --name "Palm Court (demo)")"
for n in 1 2 3; do
  call chair "$REGISTRY" add_unit --estate_id "$ESTATE" --label "Flat $n" --owner "$(addr "owner$n")" >/dev/null
done
call chair "$REGISTRY" seal_units --estate_id "$ESTATE"

propose() { call manager "$WORKS" propose --proposer "$(addr manager)" --estate_id "$ESTATE" --title "$1" --scope_hash "$(hash "$1")"; }
quote() { call manager "$WORKS" add_quote --work_id "$1" --contractor "$(addr "$2")" --amount "$3" --document_hash "$(hash "$1-$2")" >/dev/null; }

# The chair and manager sign with different accounts, so their steps can overlap.
collect_levies() {
  call chair "$FUND" open_fund --estate_id "$ESTATE" --token "$TOKEN" --reserve_bps 2500
  call chair "$FUND" set_levy --estate_id "$ESTATE" --amount 1000000000 --period 2592000
  local pids=() n
  for n in 1 2 3; do
    call "owner$n" "$FUND" pay --payer "$(addr "owner$n")" --estate_id "$ESTATE" --unit_id "$n" --amount 1000000000 & pids+=($!)
  done
  for pid in "${pids[@]}"; do wait "$pid"; done
}

step "Opening the fund (25% reserve, 100 XLM a month) while the manager collects quotes"
collect_levies & LEVIES=$!
JOB="$(propose "Replace borehole pump")"
quote "$JOB" plumber1 500000000
quote "$JOB" plumber2 620000000
wait "$LEVIES"
# The reserve must already cover the quote when a vote opens.
call manager "$WORKS" open_vote --work_id "$JOB" --quote_id 1 --voting_secs 300

step "Owners approve the pump, the chair confirms it and the reserve pays"
approve_and_pay() {
  call owner1 "$WORKS" vote --work_id "$JOB" --unit_id 1 --approve true
  call owner2 "$WORKS" vote --work_id "$JOB" --unit_id 2 --approve true
  call chair "$WORKS" confirm_and_pay --work_id "$JOB"
}
approve_and_pay & SETTLE=$!

step "Paying the security company from the operating balance"
call manager "$FUND" spend_operating --estate_id "$ESTATE" --to "$(addr plumber2)" --amount 400000000 --document_hash "$(hash "security invoice")"

step "Leaving one open vote and one job with a quote in stages"
OPEN="$(propose "Repaint stairwells")"
quote "$OPEN" plumber1 150000000
quote "$OPEN" plumber2 180000000
call manager "$WORKS" open_vote --work_id "$OPEN" --quote_id 1 --voting_secs 5184000
call owner3 "$WORKS" vote --work_id "$OPEN" --unit_id 3 --approve true
NEXT="$(propose "Resurface car park")"
call manager "$WORKS" add_staged_quote --work_id "$NEXT" --contractor "$(addr plumber1)" \
  --stages '["80000000", "160000000"]' --document_hash "$(hash "$NEXT-plumber1")" >/dev/null

wait "$SETTLE"

step "Checking the result"
STATE="$(stellar contract invoke --quiet --source "$(key chair)" --id "$FUND" --network "$NETWORK" -- fund --estate_id "$ESTATE")"
echo "estate $ESTATE: $STATE"
# 300 XLM in: 225 operating and 75 reserve. 40 and 50 XLM out.
echo "$STATE" | grep -q '"operating":"1850000000"' || { echo "unexpected operating balance" >&2; exit 1; }
echo "$STATE" | grep -q '"reserve":"250000000"' || { echo "unexpected reserve balance" >&2; exit 1; }
echo "OK"
