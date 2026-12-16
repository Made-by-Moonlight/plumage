#!/usr/bin/env bash
set -euo pipefail

oldest_glibc=2.35
app=com.madebymoonlight.plumage
target=x86_64-unknown-linux-gnu

cd "$(dirname "$0")/../.."
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -er '.packages[] | select(.name == "plumage_client_bridge") | .version')

(cd apps/gui && flutter build linux --release --build-name="$version" --build-number="$version")
built=apps/gui/build/linux/x64/release/bundle

fail() { echo "package-linux-app.sh: $*" >&2; exit 1; }
for file in "$built/plumage-desktop" "$built"/lib/*.so; do
  newest=$(readelf --version-info "$file" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1) || newest=GLIBC_0
  newest=$(printf '%s\n' "${newest#GLIBC_}" "$oldest_glibc" | sort -V | tail -1)
  [[ $newest == "$oldest_glibc" ]] || fail "$file needs glibc $newest; build it on an older system"
done
missing=$(ldd "$built/plumage-desktop" "$built"/lib/*.so 2> /dev/null | grep "not found") && fail "missing: $missing"
[[ $(nm -D --defined-only "$built/lib/libplumage_client_bridge.so") == *frb_get_rust_content_hash* ]] ||
  fail "the app lacks the Rust library"

stem=plumage-desktop-$version-$target
files=target/release-files/$stem
rm -rf "$files"
mkdir -p "$files/share/applications" target/dist
cp -R LICENSE "$built"/{plumage-desktop,data,lib} "$files/"
cp "apps/gui/linux/$app.desktop" "$files/share/applications/"
for size in 16 32 48 64 128 256 512; do
  case $size in
    48) icon=apps/tray/icons/plumage-48.png ;;
    *) icon=apps/gui/macos/Runner/Assets.xcassets/AppIcon.appiconset/app_icon_$size.png ;;
  esac
  install -D -m 644 "$icon" "$files/share/icons/hicolor/${size}x$size/apps/$app.png"
done
tar -C target/release-files -czf "target/dist/$stem.tar.gz" "$stem"
echo "target/dist/$stem.tar.gz"
