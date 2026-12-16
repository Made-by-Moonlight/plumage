#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."
published=https://github.com/Made-by-Moonlight/plumage/releases/latest/download
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p target/dist

fetch() {
  local answer
  answer=$(curl -sSL --retry 3 -o "$2" -w '%{http_code}' "$published/$1")
  [[ $answer == 200 ]] || { [[ $answer == 404 ]] && return 1; echo "package-harnesses.sh: $1: HTTP $answer" >&2; exit 1; }
}
if ! fetch SHA256SUMS "$work/sums"; then : > "$work/sums"; fi

for folder in crates/client/adapters/acp/bundles/*/; do
  name=$(jq -er .name "$folder/package.json")
  version=$(jq -er .version "$folder/package.json")
  stem=$name-$version
  [[ -z $(git status --porcelain --ignored -- "$folder") ]] || {
    echo "package-harnesses.sh: $folder has files that are not committed" >&2
    exit 1
  }
  git archive --format=tar --mtime='2000-01-01T00:00:00Z' --prefix="$stem/" "HEAD:$folder" | gzip -n > "target/dist/$stem.tar.gz"

  before=$(sed -n "s/^[0-9a-f]* [ *]$name-\([0-9].*\)\.tar\.gz$/\1/p" "$work/sums")
  if [[ $before == "$version" ]]; then
    fetch "$stem.tar.gz" "$work/published.tar.gz"
    mkdir "$work/$name" "$work/$name-published"
    tar -C "$work/$name" -xzf "target/dist/$stem.tar.gz"
    tar -C "$work/$name-published" -xzf "$work/published.tar.gz"
    diff -r "$work/$name-published" "$work/$name" >&2 || {
      echo "package-harnesses.sh: $name $version is published with other contents; raise its version" >&2
      exit 1
    }
  elif [[ -n $before && $(printf '%s\n' "$before" "$version" | sort -V | tail -1) != "$version" ]]; then
    echo "package-harnesses.sh: $name $version is older than $before, which is published" >&2
    exit 1
  fi
  echo "target/dist/$stem.tar.gz"
done
