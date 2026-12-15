#!/bin/bash
# Builds a Windows test installer like release.sh's build_windows, into target/windows-dist/<name>.
set -euo pipefail
root="$(cd "$(dirname "$0")/../../.." && pwd -P)"
if [[ $# -ne 2 || ! $1 =~ ^[a-z0-9][a-z0-9-]{0,40}$ ]]; then
    printf 'Usage: %s <build-name> <packaged-browser-folder>\n' "$0" >&2
    exit 2
fi
name=$1
browser=$2
cd "$root"
if [[ ! -f "$browser/chrome.exe" || ! -f "$browser/cm-browser-manifest.json" ]]; then
    printf 'A packaged Windows browser core is required.\n' >&2
    exit 2
fi
dist="$root/target/windows-dist/$name"
if [[ -e "$dist" ]]; then
    printf 'Preserve the existing build: %s\n' "$dist" >&2
    exit 2
fi
# shellcheck source=scripts/release/production.sh
source "$root/scripts/release/production.sh"
if ! production_server "$root/justfile"; then
    printf "The justfile's bundle-production recipe is not what scripts/release/production.sh expects.\n" >&2
    exit 2
fi
csp="$(CM_BUILD_SERVER_URL="$production_url" just _server-csp)"
(cd apps/desktop && pnpm build)
CARGO_TARGET_DIR="$root/target/windows-readiness" CM_BUILD_SERVER_URL="$production_url" \
    CM_BUILD_SERVER_KEYS="$production_keys" CM_BUILD_STORE_KEYS="$production_store_keys" TAURI_CONFIG="$csp" \
    cargo xwin build --frozen --release --target x86_64-pc-windows-msvc \
    -p cm-cli -p cm-desktop -p cm-daemon -p cm-hostctl -p cm-plugin-host -p cm-plugin-cli -p cm-runtime-service \
    --bins --features tauri/custom-protocol
release_dir="$root/target/windows-readiness/x86_64-pc-windows-msvc/release"
mkdir -p "$dist"
stage="$dist/runtime-stage"
cp -cR "$root/target/windows-runtime-stage" "$stage"
if [[ -e "$stage/browser" ]]; then
    printf 'The source runtime stage already contains a browser; preserve and inspect it.\n' >&2
    exit 2
fi
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
python3 scripts/windows/package.py "$stage" --release "$release_dir" --browser "$browser" \
    --key "$HOME/.local/share/claude-manager-release/windows/release-private.pem" \
    --build-id "cm-windows-$version-$name" --output "$dist/Claude-Manager-$version-windows-x64-setup-$name.exe"
ls -la "$dist"
