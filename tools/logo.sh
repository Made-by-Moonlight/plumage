#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
logo=assets/logo.png

draw() {
  mkdir -p "$(dirname "$2")"
  magick "$logo" -filter Lanczos -resize "$1x$1" -strip \
    -define png:exclude-chunks=date,time -define png:color-type=6 -define png:bit-depth=8 "PNG32:$2"
}

for size in 16 32 64 128 256 512 1024; do
  draw "$size" "apps/gui/macos/Runner/Assets.xcassets/AppIcon.appiconset/app_icon_$size.png"
done
for size in 16 32 48 64 128 256 512; do
  draw "$size" "apps/gui/linux/icons/plumage-$size.png"
done
for size in 24 48; do
  draw "$size" "apps/tray/icons/plumage-$size.png"
done
rail=30
draw "$rail" packages/design_system/assets/logo.png
for scale in 2 3; do
  draw $((rail * scale)) "packages/design_system/assets/$scale.0x/logo.png"
done
