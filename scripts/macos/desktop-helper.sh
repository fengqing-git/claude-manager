#!/usr/bin/env bash
# Puts the 桌面版 helper app into Claude Manager.app: Contents/Helpers/Claude.app, a copy of
# Claude Manager's own program in a bundle of its own, so each account's Claude Desktop gets its
# own Dock icon, ⌘Tab entry and menu bar (docs/claude-desktop.md 〈Dock 與工作列〉). Run after
# `tauri build` and before sign-app.sh, which signs it inside out.
#
# Usage: desktop-helper.sh <path to Claude Manager.app>
#        desktop-helper.sh dev <program>   A development helper beside a debug build:
#                                          <program's folder>/desktop-helper.noindex/Claude.app,
#                                          whose program is a link to <program>, so it follows
#                                          the build and honours CM_* settings.
set -euo pipefail

usage="usage: desktop-helper.sh <Claude Manager.app> | dev <program>"
root="$(cd "$(dirname "$0")/../.." && pwd)"

# <bundle> <identifier> <version> <minimum macOS>
write_plist() {
  local plist="$1/Contents/Info.plist"
  cat >"$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleDisplayName</key>
	<string>Claude</string>
	<key>CFBundleName</key>
	<string>Claude</string>
	<key>CFBundleExecutable</key>
	<string>claude-manager</string>
	<key>CFBundleIdentifier</key>
	<string>$2</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$3</string>
	<key>CFBundleVersion</key>
	<string>$3</string>
	<key>CFBundleIconFile</key>
	<string>icon.icns</string>
	<key>LSMinimumSystemVersion</key>
	<string>$4</string>
	<key>LSUIElement</key>
	<true/>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticTermination</key>
	<false/>
	<key>NSSupportsSuddenTermination</key>
	<false/>
</dict>
</plist>
PLIST
  plutil -lint -s "$plist"
}

# <bundle>: a fresh, empty bundle folder.
fresh_bundle() {
  rm -rf "$1"
  mkdir -p "$1/Contents/MacOS" "$1/Contents/Resources"
}

case "${1:-}" in
  dev)
    program="$(cd "$(dirname "${2:?$usage}")" && pwd)/$(basename "$2")"
    [[ -x $program ]] || { echo "no program at $program" >&2; exit 1; }
    helper="$(dirname "$program")/desktop-helper.noindex/Claude.app"
    fresh_bundle "$helper"
    ln -s "$program" "$helper/Contents/MacOS/claude-manager"
    cp "$root/apps/desktop/src-tauri/icons/icon.icns" "$helper/Contents/Resources/icon.icns"
    write_plist "$helper" "dev.zoe.claude-manager.dev.desktop" "0.0.0" "26.0"
    ;;
  "" | -*)
    echo "$usage" >&2
    exit 2
    ;;
  *)
    app="$1"
    info="$app/Contents/Info.plist"
    [[ -f $info ]] || { echo "no app at $app" >&2; exit 1; }
    identifier="$(plutil -extract CFBundleIdentifier raw -o - "$info")"
    version="$(plutil -extract CFBundleShortVersionString raw -o - "$info")"
    minimum="$(plutil -extract LSMinimumSystemVersion raw -o - "$info")"
    helper="$app/Contents/Helpers/Claude.app"
    fresh_bundle "$helper"
    # A copy, not a link: a bundle's main program must be a regular file inside it to sign.
    cp "$app/Contents/MacOS/claude-manager" "$helper/Contents/MacOS/claude-manager"
    cp "$app/Contents/Resources/icon.icns" "$helper/Contents/Resources/icon.icns"
    write_plist "$helper" "$identifier.desktop" "$version" "$minimum"
    ;;
esac
echo "Desktop helper at $helper"
