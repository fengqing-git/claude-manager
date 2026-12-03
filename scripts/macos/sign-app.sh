#!/usr/bin/env bash
# Signs Claude Manager.app from the inside out: every helper first, the app last. Uses the
# "Claude Manager Code Signing" certificate from the login keychain when it is there (one
# identity across builds, so macOS remembers Keychain and privacy permissions after updates;
# see docs/release.md), ad hoc otherwise. CM_SIGN_IDENTITY names another identity, or "-".
# Usage: sign-app.sh <path to Claude Manager.app>
set -euo pipefail

app="${1:?usage: sign-app.sh <path to Claude Manager.app>}"
default_identity="Claude Manager Code Signing"
if [[ -z ${CM_SIGN_IDENTITY:-} ]] &&
  security find-identity -p codesigning 2>/dev/null | grep -qF "\"$default_identity\""; then
  identity="$default_identity"
else
  identity="${CM_SIGN_IDENTITY:--}"
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
programs="$app/Contents/MacOS"

sign() {
  codesign --force --timestamp=none --sign "$identity" "$@"
}

# QEMU gets exactly one entitlement: Hypervisor.framework. The helpers need none.
sign --entitlements "$root/macos/qemu.entitlements" "$programs/cm-sandbox"
sign "$programs/cm-vmhelper"
sign "$programs/xray"
python3 -I "$root/scripts/xray/build.py" verify "$programs/xray" darwin-arm64
sign "$programs/cm-hostctl"
sign "$programs/cm-daemon"
sign "$programs/cm"
# The 桌面版 helper apps (desktop-helper.sh): bundles of their own, so each is sealed on its own
# first.
sign "$app/Contents/Helpers/Claude.app"
sign "$app/Contents/Helpers/Chrome.app"
sign "$app"

codesign --verify --strict --verbose=2 "$app"
echo "Signed $app ($([ "$identity" = "-" ] && echo "ad hoc" || echo "$identity"))"
