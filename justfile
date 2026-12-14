set shell := ["bash", "-euo", "pipefail", "-c"]

mod server 'apps/server/justfile'
mod worker 'apps/worker/justfile'
mod tui 'apps/tui/justfile'
mod gui 'apps/gui/justfile'

default:
    @just --list --list-submodules

check: fmt-check lint rules deny proto dart-check

fmt:
    cargo fmt --all
    dart format apps packages

fmt-check:
    cargo fmt --all --check
    dart format --output=none --set-exit-if-changed apps packages

lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

rules:
    cargo run --quiet --locked -p plumage-repo -- check

deny:
    cargo deny --locked check

proto:
    buf lint
    just proto-breaking

[script("bash")]
proto-breaking:
    set -euo pipefail
    for ref in origin/main main; do
      if git rev-parse --verify --quiet "$ref" >/dev/null && git cat-file -e "$ref:proto" 2>/dev/null; then
        buf breaking --against ".git#ref=$ref"
        exit 0
      fi
    done
    echo "proto-breaking: no proto/ on main yet, nothing to compare against"

dart-check:
    flutter pub get --enforce-lockfile
    dart analyze --fatal-infos

test:
    cargo nextest run --workspace --locked --no-tests=pass
    just gui test

run app *args:
    just {{app}} run {{args}}

verify app:
    just {{app}} verify

ci: check test

guarded-diff base="origin/main":
    cargo run --quiet --locked -p plumage-repo -- guarded-diff {{base}}
