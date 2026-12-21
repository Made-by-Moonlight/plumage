#!/usr/bin/env bash
set -euo pipefail

target=aarch64-apple-darwin
cd "$(dirname "$0")/../.."
cargo build --release --locked --target "$target" -p plumage-tray --bin plumage-tray
output=$(mktemp)

"target/$target/release/plumage-tray" > "$output" 2>&1 &
pid=$!
sleep 10
if kill -0 "$pid" 2> /dev/null; then
  kill "$pid"
  wait "$pid" || true
  echo "plumage-tray was still running after 10 seconds"
  cat "$output"
else
  status=0
  wait "$pid" || status=$?
  echo "plumage-tray had ended by 10 seconds, with status $status. Its output:"
  cat "$output"
  exit 1
fi
