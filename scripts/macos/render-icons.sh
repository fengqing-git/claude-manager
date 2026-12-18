#!/usr/bin/env bash
# Renders the app, menu bar and notification area icons from their SVG sources.
# Needs rsvg-convert (librsvg), iconutil (part of macOS) and python3.
set -euo pipefail

scripts="$(cd "$(dirname "$0")" && pwd)"
icons="$(cd "$scripts/../../apps/desktop/src-tauri/icons" && pwd)"
source_dir="$icons/source"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

render() { # <source name> <size> <output>
  rsvg-convert -w "$2" -h "$2" "$source_dir/$1.svg" -o "$3"
}

# macOS: 16 to 1024 px. Up to 64 px each size has a drawing of its own, snapped to its pixels.
iconset="$work/icon.iconset"
mkdir "$iconset"
render app-icon-16 16 "$iconset/icon_16x16.png"
render app-icon-32 32 "$iconset/icon_16x16@2x.png"
render app-icon-32 32 "$iconset/icon_32x32.png"
render app-icon-64 64 "$iconset/icon_32x32@2x.png"
for size in 128 256 512; do
  render app-icon "$size" "$iconset/icon_${size}x${size}.png"
  render app-icon $((size * 2)) "$iconset/icon_${size}x${size}@2x.png"
done
iconutil --convert icns --output "$icons/icon.icns" "$iconset"
# The default window icon: the About panel's, and the Dock's in development.
render app-icon 512 "$icons/icon.png"

# Windows: the sizes the shell picks from at 100 to 200 % scaling, each up to 48 px drawn for
# its own pixels.
ico="$work/ico"
mkdir "$ico"
for size in 16 20 24 30 32 36 40 48; do
  render "app-icon-windows-$size" "$size" "$ico/$size.png"
done
for size in 60 64 72 80 96 128 256; do
  render app-icon-windows "$size" "$ico/$size.png"
done
python3 -I "$scripts/pack-ico.py" "$icons/icon.ico" "$ico"/*.png

# The notification area shows its icon as it is, on light and dark taskbars alike: the app
# icon, 16 px at 100 % scaling (`tray::windows_icon` picks one).
mkdir -p "$icons/tray-windows"
for size in 16 20 24 32 40 48; do
  cp "$ico/$size.png" "$icons/tray-windows/$size.png"
done

# While someone else operates this computer: up to 24 px each size has a drawing of its own.
mkdir -p "$icons/tray-operated-windows"
for size in 16 20 24 32; do
  render "tray-operated-windows-$size" "$size" "$icons/tray-operated-windows/$size.png"
done
for size in 40 48; do
  render tray-operated-windows-32 "$size" "$icons/tray-operated-windows/$size.png"
done

# The menu bar draws the template 18 pt tall: 36 px on Retina displays, pixel for pixel. The
# drawing while someone else operates this computer keeps its colours and is wider.
render tray-icon 36 "$icons/tray.png"
rsvg-convert -w 52 -h 36 "$source_dir/tray-operated.svg" -o "$icons/tray-operated.png"
