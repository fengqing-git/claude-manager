#!/usr/bin/env bash
# Read-only end-to-end check of the IPC relay on the Windows PC. It deploys the relay
# (deploy-relay.sh), runs it over SSH with its port forwarded to a Unix socket on this Mac, lists
# the PC's accounts through it with ipc_probe (a handshake and instance.list only, once and then
# over several connections at the same time), ends the SSH session and checks that no relay
# process is left on the PC. It never starts, stops or changes anything there.
#
# Usage: relay-smoke.sh [--abrupt]
#   --abrupt  kills ssh instead of ending its input, as a dropped network would
# Settings as for deploy-relay.sh (CM_RV_HOST, CM_RV_KEY); CM_RV_PROBE names an ipc_probe built
# for this Mac, otherwise it is built here.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
here="$root/scripts/remote-app"
config="$HOME/.config/cm-remote-view/config"
abrupt=""
case ${1:-} in
  "") ;;
  --abrupt) abrupt=1 ;;
  *)
    echo "usage: relay-smoke.sh [--abrupt]" >&2
    exit 2
    ;;
esac

say() { printf '[冒烟测试] %s\n' "$*" >&2; }
fail() {
  say "失败：$*"
  exit 1
}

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

ps_quote() { printf "'%s'" "${1//\'/\'\'}"; }

# <PowerShell lines>: runs them on the PC in one SSH session and prints the last line of the
# answer. Windows' SSH server hands the command to PowerShell inside double quotes, so the
# scripts use single quotes only.
remote() {
  "${ssh[@]}" "$host" "$(tr '\n' ' ' <<<"$1")" </dev/null 2>>"$tmp/remote.err" | tr -d '\r' | tail -1
}

# Sets port to one in 20000-39999 that nothing listens on and that Windows does not keep for
# itself (netsh's excluded port ranges, which Hyper-V and others widen at times).
pick_port() {
  local answer token candidate free tries
  answer="$(remote "$(
    cat <<'PS'
$x = @(netsh int ipv4 show excludedportrange protocol=tcp | ForEach-Object { if ($_ -match '^\s*(\d+)\s+(\d+)') { $Matches[1] + '-' + $Matches[2] } });
$l = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | ForEach-Object { $_.LocalPort } | Sort-Object -Unique);
'taken ' + (($x + $l) -join ' ')
PS
  )")" || true
  [[ $answer == "taken "* ]] || fail "查不到 Windows 上哪些端口能用：$(tail -1 "$tmp/remote.err" 2>/dev/null)"
  for tries in $(seq 1 200); do
    candidate=$((20000 + RANDOM % 20000))
    free=1
    for token in ${answer#taken }; do
      if [[ $token == *-* ]]; then
        if ((candidate >= ${token%-*} && candidate <= ${token#*-})); then
          free=""
          break
        fi
      elif ((candidate == token)); then
        free=""
        break
      fi
    done
    if [[ -n $free ]]; then
      port=$candidate
      return
    fi
  done
  fail "找不到空闲端口。"
}

# Starts the relay over SSH with its port forwarded to $sock and waits until it is ready or
# gone; sets ssh_pid and line (its last word on standard output).
start_relay() {
  rm -f "$tmp/in" "$tmp/out" "$sock"
  mkfifo "$tmp/in"
  "${ssh[@]}" -o ServerAliveInterval=15 -o ServerAliveCountMax=3 \
    -o ExitOnForwardFailure=yes -o StreamLocalBindUnlink=yes \
    -L "$sock:127.0.0.1:$port" "$host" \
    "& $(ps_quote "$exe") --listen 127.0.0.1:$port; exit \$LASTEXITCODE" \
    <"$tmp/in" >"$tmp/out" 2>>"$tmp/err" &
  ssh_pid=$!
  # Held open while the check runs: its end tells the relay to close up.
  exec 4>"$tmp/in"
  line=""
  for _ in $(seq 1 300); do
    line="$(grep -E '^(LISTENING|PORT_BUSY|NO_DAEMON)' "$tmp/out" 2>/dev/null | tr -d '\r' | tail -1 || true)"
    [[ -n $line ]] && break
    kill -0 "$ssh_pid" 2>/dev/null || break
    sleep 0.1
  done
  say "转发程序说：$(tr -d '\r' <"$tmp/out" | tr '\n' ' ')"
}

# After the session: this run's relay (by its port) and the port itself, polled on the PC for
# up to 10 seconds in one session; all= counts every ipc_relay process there.
leftovers() {
  local script
  script="$(
    cat <<'PS'
$deadline = (Get-Date).AddSeconds(10);
do {
  $all = @(Get-CimInstance Win32_Process | Where-Object { $_.Name -like 'ipc_relay*' });
  $mine = @($all | Where-Object { $_.CommandLine -like '*127.0.0.1:@PORT@*' }).Count;
  $listening = @(Get-NetTCPConnection -State Listen -LocalPort @PORT@ -ErrorAction SilentlyContinue).Count;
  if ($mine + $listening -eq 0) { break };
  Start-Sleep -Milliseconds 500
} while ((Get-Date) -lt $deadline);
'mine=' + $mine + ' listening=' + $listening + ' all=' + $all.Count
PS
  )"
  remote "${script//@PORT@/$port}" || true
}

cleanup() {
  local status=$?
  exec 4>&-
  [[ -n ${ssh_pid:-} ]] && kill "$ssh_pid" 2>/dev/null
  [[ -n ${tmp:-} ]] && rm -rf "$tmp"
  exit "$status"
}

main() {
  host="$(setting CM_RV_HOST)"
  key="$(setting CM_RV_KEY)"
  [[ -n $host && -n $key ]] ||
    fail "缺少连接设置：给出 CM_RV_HOST=用户名@Windows电脑地址 和 CM_RV_KEY=SSH钥匙路径（环境变量或 ${config}）。"
  key="${key/#\~/$HOME}"
  ssh=(ssh -i "$key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15 -o ControlPath=none)

  local probe
  exe="$("$here/deploy-relay.sh")" || fail "部署转发程序没成功。"
  say "Windows 上的转发程序：$exe"
  probe="$(setting CM_RV_PROBE)"
  if [[ -z $probe ]]; then
    (cd "$root" && PATH="$HOME/.cargo/bin:$PATH" cargo build -q -p cm-client --example ipc_probe) >&2 ||
      fail "编译 ipc_probe 失败。"
    probe="${CARGO_TARGET_DIR:-$root/target}/debug/examples/ipc_probe"
  fi

  tmp="$(mktemp -d /tmp/cm-relay-smoke.XXXXXX)"
  trap cleanup EXIT
  sock="$tmp/relay.sock"
  pick_port
  start_relay
  # The SSH server holds back after failures, so one more try at most, after a pause.
  if [[ $line == PORT_BUSY ]]; then
    exec 4>&-
    wait "$ssh_pid" 2>/dev/null || true
    sleep 5
    pick_port
    start_relay
  fi
  [[ $line == LISTENING* ]] || fail "转发程序没有就绪：$(tail -3 "$tmp/err" | tr '\n' ' ')"

  say "经转发列出账号（只读）："
  "$probe" --socket "$sock" || fail "ipc_probe 没成功。"
  say "8 个连接同时列账号："
  "$probe" --socket "$sock" --parallel 8 | grep -E '^(DAEMON|ACCOUNTS|PARALLEL)' ||
    fail "并发连接没全部成功。"

  if [[ -n $abrupt ]]; then
    say "直接杀掉 ssh（模拟断网）…"
    kill -9 "$ssh_pid"
  else
    say "结束 ssh 的输入（模拟正常断开）…"
  fi
  exec 4>&-
  local code=0
  wait "$ssh_pid" 2>/dev/null || code=$?
  ssh_pid=""
  say "ssh 已退出（代码 ${code}）。转发程序的连接记录："
  grep -E '^(OPEN|CLOSE|ipc_relay:)' "$tmp/err" | tr -d '\r' >&2 || true

  local left
  left="$(leftovers)"
  say "Windows 上的残留（本次端口 ${port}）：${left:-（查不到）}"
  [[ $left == "mine=0 listening=0 "* ]] || fail "Windows 上这次的转发程序或端口还在。"
  say "通过。"
}

main "$@"
