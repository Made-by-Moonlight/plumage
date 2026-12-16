#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -er '.packages[] | select(.name == "plumage_client_bridge") | .version')

(cd apps/gui && flutter build macos --release --build-name="$version" --build-number="$version")

app=apps/gui/build/macos/Build/Products/Release/Plumage.app
plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$app/Contents/Info.plist"; }
[[ $(plist CFBundleName) == Plumage ]]
[[ $(plist CFBundleShortVersionString) == "$version" ]]
[[ $(plist CFBundleIdentifier) == com.madebymoonlight.plumage ]]
test -f "$app/Contents/Resources/AppIcon.icns"
[[ " $(lipo -archs "$app/Contents/MacOS/Plumage") " == *" arm64 "* ]]
core=$app/Contents/Frameworks/core_bridge.framework/core_bridge
[[ $(nm -gU "$core") == *frb_get_rust_content_hash* ]] || { echo "package-app.sh: $core lacks the Rust library" >&2; exit 1; }
codesign --verify --deep --strict "$app"
[[ $(codesign --display --entitlements - "$app") == *com.apple.security.network.client* ]]

mkdir -p target/dist
rm -f target/dist/Plumage.app.zip
ditto -c -k --sequesterRsrc --keepParent "$app" target/dist/Plumage.app.zip
echo target/dist/Plumage.app.zip
