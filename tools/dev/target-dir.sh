#!/usr/bin/env bash
set -euo pipefail

cargo metadata --format-version 1 --no-deps --offline |
  sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p'
