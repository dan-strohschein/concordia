#!/usr/bin/env bash
# Plays the co-op sample on this machine: a server, and N client windows with simulated lag.
# `just coop` builds what this needs and runs it. Usage: play.sh CLIENTS LATENCY_MS JITTER_MS LOSS
# (one way each, so the round trip gets twice the latency). Extra flags go to every client.
set -euo pipefail

clients=${1:-2} latency=${2:-0} jitter=${3:-0} loss=${4:-0}
shift $(($# < 4 ? $# : 4))
[[ $clients =~ ^[1-4]$ ]] || { echo "play.sh: 1 to 4 clients, not '$clients'" >&2; exit 1; }

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
concordia=${CONCORDIA_BIN:-${CARGO_TARGET_DIR:-$root/target}/release/concordia}
pin=$here/.concordia/net/server.cert.der
players=()

stop() {
    trap - EXIT INT TERM
    kill "${players[@]}" "$server" 2>/dev/null || true
    wait 2>/dev/null || true
}

# Clients trust the certificate this server writes, not an earlier one's.
rm -f "$pin"
"$concordia" run --project "$here" --server &
server=$!
trap stop EXIT INT TERM
until [[ -s $pin ]]; do
    kill -0 "$server" 2>/dev/null || { echo "play.sh: the server stopped" >&2; exit 1; }
    sleep 0.1
done

for ((i = 1; i <= clients; i++)); do
    "$concordia" run --project "$here" --connect --title "Ember yard: window $i" \
        --latency-ms "$latency" --jitter-ms "$jitter" --loss "$loss" "$@" &
    players+=($!)
done
wait "${players[@]}"
