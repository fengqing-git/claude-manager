#!/usr/bin/env bash
# Puts everything a Linux VM needs next to the helper in <target>/<profile>: QEMU (as
# cm-sandbox), its firmware and licenses, the Linux side of the management bridge, and the
# display program Claude Desktop's windows come through (linux-desktop/cm-desktop-display).
# Usage: vm-assets.sh <target folder> <profile>
set -euo pipefail

target="${1:?usage: vm-assets.sh <target folder> <profile>}"
profile="${2:?usage: vm-assets.sh <target folder> <profile>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
programs="$target/$profile"

"$root/scripts/macos/build-qemu.sh" "$target"
version="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["qemu"]["version"])' "$root/scripts/macos/qemu-lock.json")"
built="$target/qemu/$version"

mkdir -p "$programs/qemu/licenses" "$programs/linux-bridge" "$programs/linux-desktop"
# QEMU runs as cm-sandbox, the name Activity Monitor and ps show for each account's Linux.
install -m 0755 "$built/qemu-system-aarch64" "$programs/cm-sandbox"
xattr -c "$programs/cm-sandbox"
codesign --force --sign "${CM_SIGN_IDENTITY:--}" --entitlements "$root/macos/qemu.entitlements" \
  "$programs/cm-sandbox"
# Folders set up before the rename hold QEMU under its own name too.
rm -f "$programs/qemu-system-aarch64"
install -m 0644 "$built/share/edk2-aarch64-code.fd" "$built/share/edk2-arm-vars.fd" "$programs/qemu/"
cp -R "$built/licenses/." "$programs/qemu/licenses/"

rustup target add aarch64-unknown-linux-musl >/dev/null 2>&1
(
  cd "$root"
  CARGO_TARGET_DIR="$target" cargo zigbuild --release --target aarch64-unknown-linux-musl \
    -p cm-guest-bridge --bin cm-guest-bridge --no-default-features --features guest
  CARGO_TARGET_DIR="$target" cargo zigbuild --release --target aarch64-unknown-linux-musl \
    -p cm-desktop-display --bin cm-desktop-display
)
install -m 0755 "$target/aarch64-unknown-linux-musl/release/cm-guest-bridge" \
  "$programs/linux-bridge/cm-guest-bridge"
install -m 0755 "$target/aarch64-unknown-linux-musl/release/cm-desktop-display" \
  "$programs/linux-desktop/cm-desktop-display"
echo "VM assets are ready in $programs"
