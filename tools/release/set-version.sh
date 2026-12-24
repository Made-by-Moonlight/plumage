#!/usr/bin/env bash
set -euo pipefail

version=${1:?usage: set-version.sh 1.2.3}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
cd "$(dirname "$0")/../.."
sed -i.before '/^\[workspace\.package\]/,/^\[/s/^version = .*/version = "'"$version"'"/' Cargo.toml
rm Cargo.toml.before
cargo update --quiet --workspace
cargo metadata --locked --no-deps --format-version 1 |
  jq -e --arg version "$version" '[.packages[].version] | all(. == $version)' > /dev/null
