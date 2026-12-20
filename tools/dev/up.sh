#!/usr/bin/env bash
set -euo pipefail

usage='usage: up.sh SERVER_BINARY WORKER_BINARY'
server_bin=${1:?$usage}
worker_bin=${2:?$usage}

echo "up: no dependencies to start while the store is SQLite"

pids=()
stop() {
  trap - EXIT INT TERM
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
  done
  for pid in "${pids[@]}"; do
    wait "$pid" 2>/dev/null || true
  done
}
trap stop EXIT
trap 'exit 130' INT TERM

"$server_bin" &
server=$!
pids+=("$server")
"$worker_bin" &
pids+=("$!")

wait "$server"
