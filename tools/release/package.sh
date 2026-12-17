#!/usr/bin/env bash
set -euo pipefail

programs=(plumage plumage-roost plumage-relay plumage-server)
packages=(-p plumage-tui -p plumage-roost -p plumage-client-mcp -p plumage-server)
oldest_glibc=2.17

target=${1:?usage: package.sh x86_64-unknown-linux-gnu|aarch64-apple-darwin}
if [[ $target == *-linux-gnu ]]; then
  programs+=(plumage-tray)
  packages+=(-p plumage-tray)
fi
cd "$(dirname "$0")/../.."
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -er '[.packages[].version] | unique | if length == 1 then .[0] else error("crates differ in version") end')
bins=("${programs[@]/#/--bin=}")
export CARGO_PROFILE_RELEASE_STRIP=symbols

rustup target add "$target"
case $target in
  *-linux-gnu) cargo zigbuild --release --locked --target "$target.$oldest_glibc" "${packages[@]}" "${bins[@]}" ;;
  *-apple-darwin) cargo build --release --locked --target "$target" "${packages[@]}" "${bins[@]}" ;;
  *) echo "package.sh: $target is not a target Plumage is released for" >&2; exit 2 ;;
esac

built=target/$target/release
for program in "${programs[@]}"; do
  if [[ $target == *-linux-gnu ]]; then
    newest=$(readelf --version-info "$built/$program" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
    newest=$(printf '%s\n' "${newest#GLIBC_}" "$oldest_glibc" | sort -V | tail -1)
    [[ $newest == "$oldest_glibc" ]] || { echo "package.sh: $program needs glibc $newest" >&2; exit 1; }
    needs=$(readelf --dynamic "$built/$program" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
    if grep -vE '^(lib(c|m|dl|rt|pthread)\.so\.[0-9]+|ld-linux-x86-64\.so\.2)$' <<< "$needs"; then
      echo "package.sh: $program links to the libraries above, which a machine may not have" >&2
      exit 1
    fi
  else
    codesign --force --sign - "$built/$program"
    codesign --verify --strict "$built/$program"
  fi
  said=$("$built/$program" --version)
  [[ $said == "$program $version" ]] || { echo "package.sh: $program says it is '$said'" >&2; exit 1; }
done

lay_out() {
  stem=$1-$version-$target
  files=target/release-files/$stem
  shift
  rm -rf "$files"
  mkdir -p "$files" target/dist
  cp LICENSE "${@/#/$built/}" "$files/"
}
pack() {
  COPYFILE_DISABLE=1 tar -C target/release-files -czf "target/dist/$stem.tar.gz" "$stem"
  echo "target/dist/$stem.tar.gz"
}
lay_out plumage plumage plumage-roost plumage-relay plumage-server
pack
if [[ $target == *-linux-gnu ]]; then
  start=com.madebymoonlight.plumage.start
  lay_out plumage-tray plumage-tray
  install -D -m 644 "apps/tray/linux/$start.desktop" "$files/share/applications/$start.desktop"
  for size in 64 128 256; do
    install -D -m 644 "apps/gui/macos/Runner/Assets.xcassets/AppIcon.appiconset/app_icon_$size.png" \
      "$files/share/icons/hicolor/${size}x$size/apps/$start.png"
  done
  pack
fi
