#!/usr/bin/env bash
# Puts the IPC relay (crates/cm-client/examples/ipc_relay.rs) on the Windows PC, building it
# first when needed, and prints where it is there: the only line on standard output.
#
# The relay goes to <home of the SSH user>\AppData\Local\Temp\cm-remote-app\ipc_relay-<first 12
# hex digits of its SHA-256>.exe, copied only when that file is missing or differs; older copies
# that are not running are removed. Nothing else on the PC changes.
#
# Settings, from the environment or else ~/.config/cm-remote-view/config (lines of NAME=value):
#   CM_RV_HOST       user@host of the Windows PC (required)
#   CM_RV_KEY        the SSH private key for it (required)
#   CM_RV_RELAY_EXE  a relay built already, instead of building one here
# The build needs cargo-xwin; it goes to $CARGO_TARGET_DIR (absolute) or the checkout's target/.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
config="$HOME/.config/cm-remote-view/config"
remote_dir='AppData\Local\Temp\cm-remote-app'

say() { printf '[部署转发程序] %s\n' "$*" >&2; }
fail() {
  say "$*"
  exit 1
}

# <name>: from the environment, else the last NAME=value line of the config file.
setting() {
  local value
  value="$(printenv "$1" || true)"
  if [[ -z $value && -f $config ]]; then
    value="$(sed -n -E "s/^[[:space:]]*(export[[:space:]]+)?$1=//p" "$config" | tail -1)"
    value="${value%\"}"
    value="${value#\"}"
    value="${value%\'}"
    value="${value#\'}"
  fi
  printf '%s' "$value"
}

build() {
  local dir llvm=""
  # LLVM tools such as llvm-rc, when an official LLVM release is unpacked there.
  for dir in "$HOME"/Library/Caches/llvm-official-*/bin; do
    if [[ -d $dir ]]; then
      llvm+="$dir:"
    fi
  done
  export PATH="/Library/Developer/CommandLineTools/usr/bin:$HOME/.cargo/bin:$llvm$PATH"
  command -v cargo-xwin >/dev/null || fail "找不到 cargo-xwin：先运行 cargo install cargo-xwin。"
  say "编译 Windows 转发程序（代码没变时很快）…"
  (cd "$root" && cargo xwin build --release --target x86_64-pc-windows-msvc \
    -p cm-client --example ipc_relay) >&2 || fail "编译转发程序失败。"
  relay="${CARGO_TARGET_DIR:-$root/target}/x86_64-pc-windows-msvc/release/examples/ipc_relay.exe"
}

sha256() {
  if command -v shasum >/dev/null; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    sha256sum "$1" | cut -d' ' -f1
  fi
}

# <PowerShell lines>: runs them on the PC as one command and prints the last line of its answer.
# Windows' SSH server hands the command to PowerShell inside double quotes, so the scripts use
# single quotes only.
remote() {
  local script
  script="${1//@DIR@/$remote_dir}"
  script="${script//@NAME@/$name}"
  script="${script//@SHA@/$sha}"
  "${ssh[@]}" "$host" "$(tr '\n' ' ' <<<"$script")" </dev/null 2>"$errors" | tr -d '\r' | tail -1
}

main() {
  host="$(setting CM_RV_HOST)"
  key="$(setting CM_RV_KEY)"
  [[ -n $host && -n $key ]] ||
    fail "缺少连接设置：在环境变量里给出 CM_RV_HOST=用户名@Windows电脑地址 和 CM_RV_KEY=SSH钥匙路径，或把这两行写进 ${config}。"
  key="${key/#\~/$HOME}"
  [[ -f $key ]] || fail "找不到 SSH 钥匙：$key"
  ssh=(ssh -i "$key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15 -o ControlPath=none)
  scp=(scp -i "$key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15 -o ControlPath=none)

  relay="$(setting CM_RV_RELAY_EXE)"
  if [[ -z $relay ]]; then
    build
  fi
  [[ -f $relay ]] || fail "找不到转发程序：$relay"
  sha="$(sha256 "$relay")"
  name="ipc_relay-${sha:0:12}.exe"
  errors="$(mktemp "${TMPDIR:-/tmp}/cm-deploy-relay.XXXXXX")"
  trap 'rm -f "$errors"' EXIT

  local answer
  answer="$(remote "$(
    cat <<'PS'
$ErrorActionPreference = 'Stop';
$d = Join-Path $HOME '@DIR@'; $p = Join-Path $d '@NAME@';
if ((Test-Path -LiteralPath $p) -and ((Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash -eq '@SHA@')) { 'present ' + $p }
else { New-Item -ItemType Directory -Force -Path $d | Out-Null; 'absent ' + $p }
PS
  )")" || true
  case $answer in
    "present "*) ;;
    "absent "*)
      say "复制转发程序到 Windows 的临时文件夹…"
      "${scp[@]}" -q "$relay" "$host:${remote_dir//\\//}/$name.part" 2>"$errors" ||
        fail "复制失败：$(tail -1 "$errors")"
      answer="$(remote "$(
        cat <<'PS'
$ErrorActionPreference = 'Stop';
$d = Join-Path $HOME '@DIR@'; $n = '@NAME@'; $p = Join-Path $d $n; $t = $p + '.part';
if ((Get-FileHash -LiteralPath $t -Algorithm SHA256).Hash -ne '@SHA@') { Remove-Item -LiteralPath $t -Force; 'damaged' }
else { Move-Item -LiteralPath $t -Destination $p -Force;
  Get-ChildItem -LiteralPath $d -Filter 'ipc_relay-*.exe' | Where-Object { $_.Name -ne $n } | Remove-Item -Force -ErrorAction SilentlyContinue;
  'present ' + $p }
PS
      )")" || true
      [[ $answer == "present "* ]] || fail "复制后的文件校验不对（${answer:-$(tail -1 "$errors")}）。"
      ;;
    *) fail "连不上 Windows 电脑或看不懂它的回答：${answer:-$(tail -1 "$errors")}" ;;
  esac
  printf '%s\n' "${answer#present }"
}

main "$@"
