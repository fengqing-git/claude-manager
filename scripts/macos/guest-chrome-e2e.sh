#!/usr/bin/env bash
# Google Chrome in an account's Linux, end to end on a throwaway VM, beside the installed Claude
# Manager and without touching it (crates/cm-daemon/tests/desktop_real_vm.rs). Its data lives in
# $CM_CHAIN_HOME; the installed app's VM helper, QEMU and Linux bridge are only read, through
# links. Debug builds only: never `just install` or `just bundle`, never the production profile,
# and nothing is ever killed by name.
#
# Usage: guest-chrome-e2e.sh <step>
#   prepare  the data folder, and a copy of the installed app's base Linux image (read only)
#   build    the display program for Linux, the dev proxy and the harness (no VM)
#   opens    VM: a fresh account, Claude Desktop installed, opened, closed, opened again
#   chrome   VM: Google Chrome in the account of the last run (CM_CHAIN_FRESH=1 for a new one,
#            which replaces it)
#   serve    VM: that account's daemon, until Ctrl-C or `stop`
#   app      the development app and its helpers, built (no VM)
#   vite     the frontend's development server on port 1420, for `run-app`
#   run-app  the development app, on the daemon `serve` runs
#   stop     asks `serve` to stop
#   disk     free space and what this run takes
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
base="/Users/Shared/cmdev"
export CM_CHAIN_HOME="${CM_CHAIN_HOME:-$base/h}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export PATH="$HOME/.cargo/bin:$PATH" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
export TMPDIR="/private/tmp/cmch/"
export CM_VMHELPER="$CM_CHAIN_HOME/chain/vm/MacOS/cm-vmhelper"
export CM_CHAIN_DISPLAY="${CM_CHAIN_DISPLAY:-$CARGO_TARGET_DIR/aarch64-unknown-linux-musl/release/cm-desktop-display}"
# This network rewrites plain DNS and does not reach the dev proxy's own DNS-over-HTTPS server.
export CM_CHAIN_SOCKS_ARGS="${CM_CHAIN_SOCKS_ARGS---doh-endpoint https://dns.google/dns-query}"
# Settings of another run must not leak into this one.
unset CM_HOME CM_PROFILE CM_RUNTIME CM_SECRETS CM_DAEMON_BIN CM_CHAIN_APP CM_CHAIN_REUSE

installed="$HOME/Library/Application Support/dev.zoe.claude-manager/components/linux"
# Kept free on the disk, and what a VM run may add.
keep_gb=8
vm_gb=10

die() {
  echo "$*" >&2
  exit 1
}

# Not in a home folder: account VMs share folders from there, and the run's keyring password
# lives in this one.
case "$CM_CHAIN_HOME" in
  "$HOME" | "$HOME"/*) die "CM_CHAIN_HOME must be outside the home folder: $CM_CHAIN_HOME" ;;
  /*) ;;
  *) die "CM_CHAIN_HOME must be absolute" ;;
esac

free_gb() {
  df -g /Users/Shared | awk 'NR == 2 { print $4 }'
}

need_space() {
  local free
  free="$(free_gb)"
  ((free >= keep_gb + $1)) || die "only ${free} GB free; this step wants $1 GB on top of the $keep_gb GB kept free"
}

folders() {
  mkdir -p "$TMPDIR" "$CM_CHAIN_HOME/components"
  chmod 700 "$TMPDIR" "$base" "$CM_CHAIN_HOME" 2>/dev/null || true
}

harness() {
  cargo test -p cm-daemon --features fake --test desktop_real_vm "$@"
}

# <test name>
run_vm() {
  need_space "$vm_gb"
  folders
  [[ -f $CM_CHAIN_HOME/components/linux/current ]] || die "run the prepare step first"
  [[ -f $CM_CHAIN_DISPLAY ]] || die "run the build step first"
  ! lsof -nP -iTCP:"${CM_CHAIN_SOCKS_PORT:-21095}" -sTCP:LISTEN >/dev/null 2>&1 ||
    die "port ${CM_CHAIN_SOCKS_PORT:-21095} is taken; is another run still up?"
  harness -- --ignored --nocapture --exact "$1"
}

cd "$root"
case "${1:-}" in
  prepare)
    mkdir -p "$base"
    folders
    if [[ ! -f $CM_CHAIN_HOME/components/linux/current ]]; then
      [[ -f $installed/current ]] || die "the installed app has no base image at $installed"
      # A clone (APFS): next to no space, and the source is only read.
      cp -Rc "$installed" "$CM_CHAIN_HOME/components/"
    fi
    echo "base image $(cat "$CM_CHAIN_HOME/components/linux/current") in $CM_CHAIN_HOME"
    ;;
  build)
    need_space 5
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
      cargo build --release --target aarch64-unknown-linux-musl \
      -p cm-desktop-display --bin cm-desktop-display
    cargo build -p cm-instance --example dev_socks
    harness --no-run
    ;;
  opens)
    run_vm opens_claude_desktop_from_scratch_then_reuses_it
    ;;
  chrome)
    if [[ -z ${CM_CHAIN_FRESH:-} ]]; then
      [[ -f $CM_CHAIN_HOME/chain/state.json ]] || die "no account yet: run opens, or set CM_CHAIN_FRESH=1"
      export CM_CHAIN_REUSE=1
    fi
    run_vm google_chrome_is_the_accounts_browser
    echo "report $CM_CHAIN_HOME/chain/chrome-report.txt, pictures $CM_CHAIN_HOME/chain/frames/"
    ;;
  serve)
    run_vm serve_for_the_app
    ;;
  app)
    need_space 5
    # The development identifier, built in: never the installed app's.
    TAURI_CONFIG="$(cat apps/desktop/src-tauri/tauri.dev.conf.json)" cargo build -p cm-desktop
    scripts/macos/desktop-helper.sh dev "$CARGO_TARGET_DIR/debug/claude-manager"
    ;;
  vite)
    cd apps/desktop
    exec pnpm dev
    ;;
  run-app)
    program="$CARGO_TARGET_DIR/debug/claude-manager"
    [[ -x $program ]] || die "run the app step first"
    [[ -S $CM_CHAIN_HOME/run/cm.sock ]] || die "start the serve step first"
    lsof -nP -iTCP:1420 -sTCP:LISTEN >/dev/null 2>&1 || die "start the vite step first"
    # CM_DAEMON_BIN: the app must never start a daemon of its own here.
    CM_HOME="$CM_CHAIN_HOME" CM_PROFILE=dev CM_DAEMON_BIN=/usr/bin/false exec "$program"
    ;;
  stop)
    touch "$CM_CHAIN_HOME/chain/stop"
    ;;
  disk)
    echo "free: $(free_gb) GB (kept free: $keep_gb GB)"
    du -sh "$CM_CHAIN_HOME" "$CM_CHAIN_HOME-share" "$CARGO_TARGET_DIR" 2>/dev/null || true
    ;;
  *)
    sed -n '/^# Usage/,/^set /p' "$0" | sed '$d' >&2
    exit 2
    ;;
esac
