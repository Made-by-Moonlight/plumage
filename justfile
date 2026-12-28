set shell := ["bash", "-euo", "pipefail", "-c"]

dart_sources := "apps/gui/lib apps/gui/test packages/design_system/lib packages/core_bridge/lib"

mod server 'apps/server/justfile'
mod worker 'apps/worker/justfile'
mod tui 'apps/tui/justfile'
mod roost 'apps/roost/justfile'
mod tray 'apps/tray/justfile'
mod gui 'apps/gui/justfile'
mod client-app 'crates/client/app/justfile'

default:
    @just --list --list-submodules

check: fmt-check lint rules deny proto gen-check dart-check

fmt:
    cargo fmt --all
    dart format {{dart_sources}}

fmt-check:
    cargo fmt --all --check
    dart format --output=none --set-exit-if-changed {{dart_sources}}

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
      if git rev-parse --verify --quiet "$ref" >/dev/null && base=$(git merge-base HEAD "$ref") && git cat-file -e "$base:proto" 2>/dev/null; then
        buf breaking --against ".git#ref=$base"
        exit 0
      fi
    done
    echo "proto-breaking: no proto/ where the branch began, nothing to compare against"

gen:
    cd packages/core_bridge && flutter_rust_bridge_codegen generate
    cargo fmt -p plumage_client_bridge

gen-check: gen
    git diff --exit-code -- crates/client/bridge/src/frb_generated.rs packages/core_bridge/lib/src/generated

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

package target:
    tools/release/package.sh {{target}}

package-harnesses:
    tools/release/package-harnesses.sh

logo:
    tools/logo.sh

package-linux-app:
    tools/release/package-linux-app.sh

package-app:
    tools/release/package-app.sh

guarded-diff base="origin/main":
    cargo run --quiet --locked -p plumage-repo -- guarded-diff {{base}}

new kind side name:
    cargo run --quiet --locked -p plumage-repo -- new {{kind}} {{side}} {{name}}

up:
    cargo build --locked -p plumage-server -p plumage-worker
    tools/dev/up.sh "$(tools/dev/target-dir.sh)/debug/plumage-server" "$(tools/dev/target-dir.sh)/debug/plumage-worker"
