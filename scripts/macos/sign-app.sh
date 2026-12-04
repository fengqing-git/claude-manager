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
core="$app/Contents/Resources/browser/Chromium.app"
devtools="$app/Contents/Resources/mcp/chrome-devtools"

python3 -I "$root/scripts/mcp/stage.py" verify "$devtools"

python3 - "$root" "$core" "$identity" <<'PY'
import sys
from pathlib import Path

sys.path.insert(0, str(Path(sys.argv[1]) / "scripts/browser"))
from package_macos import signer_certificate, verify_signer

verify_signer(Path(sys.argv[2]), signer_certificate(sys.argv[3]))
PY

sign() {
  codesign --force --timestamp=none --sign "$identity" "$@"
}

# QEMU gets exactly one entitlement: Hypervisor.framework. The helpers need none.
sign --entitlements "$root/macos/qemu.entitlements" "$programs/cm-sandbox"
sign "$programs/cm-vmhelper"
sign "$programs/xray"
python3 -I "$root/scripts/xray/build.py" verify "$programs/xray" darwin-arm64
sign "$programs/cm-browser-launcher"
codesign --verify --deep --strict "$core"
sign "$programs/cm-hostctl"
sign --preserve-metadata=entitlements,flags,runtime "$devtools/node"
python3 -I "$root/scripts/mcp/stage.py" refresh-signed-node "$devtools"
sign "$programs/cm-daemon"
sign "$programs/cm"
# The 桌面版 helper apps (desktop-helper.sh): bundles of their own, so each is sealed on its own
# first.
sign "$app/Contents/Helpers/Claude.app"
sign "$app/Contents/Helpers/Chrome.app"
sign "$app"

codesign --verify --strict --verbose=2 "$app"
echo "Signed $app ($([ "$identity" = "-" ] && echo "ad hoc" || echo "$identity"))"
