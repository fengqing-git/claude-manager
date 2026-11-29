#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
binaries="$root/apps/desktop/src-tauri/binaries"
triple="$(rustc -vV | sed -n 's/^host: //p')"
if [[ "$triple" != "aarch64-apple-darwin" ]]; then
  echo "The native browser bundle currently requires macOS arm64." >&2
  exit 1
fi
python3 - "$binaries/browser/Chromium.app/Contents/Resources/cm-browser-manifest.json" <<'PY'
import json
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
if not path.is_file():
    raise SystemExit("Stage the verified production browser with scripts/browser/package_macos.py before bundling.")
manifest = json.loads(path.read_text())
if (manifest.get("version") != 1 or manifest.get("platform") != "macos-arm64"
        or manifest.get("gate_build") is not False or manifest.get("spawn_broker") != 1
        or manifest.get("network_ipc") != 1 or manifest.get("fingerprint_algorithm") != 2
        or manifest.get("devtools_ipc") != 1):
    raise SystemExit("The browser resources are not a production bundle.")
PY
xcrun clang -Wall -Wextra -Werror -O2 -arch arm64 -mmacosx-version-min=14.0 \
  "$root/macos/browser-launcher/main.c" -lsandbox \
  -o "$binaries/cm-browser-launcher-$triple"
chmod 0755 "$binaries/cm-browser-launcher-$triple"
