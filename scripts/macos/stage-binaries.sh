#!/usr/bin/env bash
# Copies the release helpers to where Tauri's `externalBin` looks for them: one file per
# program, suffixed with the target triple (the bundler drops the suffix again). Also stages
# QEMU's firmware and licenses (Resources/qemu), Xray-core's licenses and source offer
# (Resources/xray-core), the Linux side of the management bridge
# (Resources/linux-bridge), Claude Desktop's display program for Linux (Resources/linux-desktop),
# the license texts of the Rust crates and npm packages in the app with its own LICENSE and
# NOTICE (Resources/THIRD-PARTY-LICENSES.txt, LICENSE, NOTICE), and the pinned Debian packages
# Linux's first-time setup installs (Resources/linux-packages), downloading any missing ones
# from Debian and checking every file against its pin.
# Usage: stage-binaries.sh <cargo release folder>
set -euo pipefail

release_dir="${1:?usage: stage-binaries.sh <cargo release folder>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
binaries="$root/apps/desktop/src-tauri/binaries"
triple="$(rustc -vV | sed -n 's/^host: //p')"

mkdir -p "$binaries"
bash "$root/scripts/macos/stage-browser.sh"
for program in cm cm-daemon cm-vmhelper cm-hostctl cm-plugin-host cm-plugin cm-sandbox xray; do
  install -m 0755 "$release_dir/$program" "$binaries/$program-$triple"
done
# QEMU's name before it ran as cm-sandbox.
rm -f "$binaries/qemu-system-aarch64-$triple"
# Only the build scripts/xray pins may ship (`just xray release` puts it in the folder).
python3 -I "$root/scripts/xray/build.py" verify "$binaries/xray-$triple" darwin-arm64
rm -rf "$binaries/qemu" "$binaries/xray-core" "$binaries/linux-bridge" "$binaries/linux-desktop" \
  "$binaries/licenses"
cp -R "$release_dir/qemu" "$binaries/qemu"
mkdir -p "$binaries/xray-core"
cp -R "$release_dir/xray-core/licenses" "$binaries/xray-core/licenses"
cp -R "$release_dir/linux-bridge" "$binaries/linux-bridge"
cp -R "$release_dir/linux-desktop" "$binaries/linux-desktop"
mkdir -p "$binaries/licenses"
cp "$root/LICENSE" "$root/NOTICE" "$binaries/licenses/"
# The license texts of QEMU and what it links come from its pinned sources (downloaded once).
qemu_sources="$(cd "$release_dir/.." && pwd)/qemu-source"
python3 -I "$root/scripts/release/qemu_source.py" --cache "$qemu_sources" fetch
python3 -I "$root/scripts/release/licenses.py" generate --qemu-cache "$qemu_sources" \
  --output "$binaries/licenses/THIRD-PARTY-LICENSES.txt"
echo "Staged the helpers for $triple in $binaries"

python3 -I "$root/scripts/mcp/stage.py" stage --platform macos-arm64 \
  --output "$binaries/mcp/chrome-devtools"

case "$triple" in
  aarch64-*) guest_arch=arm64 ;;
  x86_64-*) guest_arch=amd64 ;;
  *) echo "No Debian packages are pinned for $triple" >&2; exit 1 ;;
esac
python3 -I "$root/scripts/linux-packages/packages.py" stage --arch "$guest_arch" \
  --output "$binaries/linux-packages"
