#!/usr/bin/env bash
# Runs a development build of Claude Manager on this Mac against the background service of a
# Windows PC. The app's socket is an SSH tunnel to a relay program on Windows (put there by
# deploy-relay.sh), which passes each connection on to the service; quitting the app ends both.
#
# Usage: scripts/remote-app/remote-app.sh          connect and start the app
#        scripts/remote-app/remote-app.sh build    build the program it runs
#
# Settings, from the environment or from NAME=value lines in ~/.config/cm-remote-view/config:
#   CM_RV_HOST  user@host of the Windows PC (required)
#   CM_RV_KEY   the SSH private key for it (required)
# CARGO_TARGET_DIR picks the build folder (default: target). Each run's logs are kept in
# ~/Library/Logs/cm-remote-app/<date-time>/.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
[[ $target == /* ]] || target="$PWD/$target"
# CM_RA_PROGRAM and CM_RA_RETRY_WAIT are for scripts/remote-app/test/local-test.sh only.
program="${CM_RA_PROGRAM:-$target/release/claude-manager}"
retry_wait="${CM_RA_RETRY_WAIT:-5}"
config="$HOME/.config/cm-remote-view/config"
# Port ranges Windows keeps for itself, as seen so far ("first-last", separated by spaces); the
# PC is asked as well, so this only adds to its answer.
KNOWN_EXCLUDED="23420-23619"

# Run on the PC to see which ports are taken: the ranges Windows keeps for itself and the ports
# something listens on, as "taken <first-last ...> <port ...>". Single quotes only (see remote).
IFS= read -r -d '' pick_script <<'PS' || true
$x = @(netsh int ipv4 show excludedportrange protocol=tcp | ForEach-Object { if ($_ -match '^\s*(\d+)\s+(\d+)') { $Matches[1] + '-' + $Matches[2] } });
$l = @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | ForEach-Object { $_.LocalPort } | Sort-Object -Unique);
'taken ' + (($x + $l) -join ' ')
PS

host="" key="" config_host="" config_key="" real="" exe="" home="" sock="" port=""
ssh_pid="" ssh_status="" ssh_forced="" err_mark=0 drain_pid="" app_pid="" app_started=""
mac_version="" daemon_version="" ended="" logs="" stamp="" started=0 cleaned=""
ssh=()

say() { printf '[远程 App] %s\n' "$*"; }

fail() {
  ended="失败——$*"
  say "$*" >&2
  exit 1
}

usage() {
  cat <<'USAGE'
用法：
  scripts/remote-app/remote-app.sh          连上 Windows，启动开发版 App；退出 App 即断开
  scripts/remote-app/remote-app.sh build    构建开发版 App
设置（环境变量，或写成 NAME=值 的行放进 ~/.config/cm-remote-view/config）：
  CM_RV_HOST        Windows 电脑的 SSH 地址，如 用户名@主机（必填）
  CM_RV_KEY         SSH 钥匙路径（必填）
  CARGO_TARGET_DIR  构建目录（默认是仓库里的 target）
USAGE
}

build() {
  cd "$root/apps/desktop"
  pnpm install --frozen-lockfile
  pnpm build
  cd "$root"
  # Its own identifier keeps the login item and app folders apart from the installed app's.
  PATH="$HOME/.cargo/bin:$PATH" CARGO_TARGET_DIR="$target" \
    TAURI_CONFIG='{"identifier":"dev.zoe.claude-manager.remote"}' \
    cargo build --release -p cm-desktop --features tauri/custom-protocol
  say "构建完成，开发版 App 在 $target/release/claude-manager"
}

# <text>: that text without white space around it.
trim() {
  local text=$1
  text="${text#"${text%%[![:space:]]*}"}"
  text="${text%"${text##*[![:space:]]}"}"
  printf '%s' "$text"
}

# <text>: an extended regular expression matching exactly that text.
regex_quote() { printf '%s' "$1" | sed 's/[][\.*^$+?(){}|]/\\&/g'; }

# <text>: a PowerShell string literal of that text.
ps_quote() {
  local quote="'"
  printf "'%s'" "${1//$quote/$quote$quote}"
}

# <path>: the same file with every symbolic link on the way resolved.
real_path() {
  local path=$1 link count=0
  while [[ -L $path ]] && ((count++ < 40)); do
    link="$(readlink "$path")"
    case $link in
      /*) path=$link ;;
      *) path="$(dirname "$path")/$link" ;;
    esac
  done
  printf '%s/%s\n' "$(cd "$(dirname "$path")" && pwd -P)" "$(basename "$path")"
}

# <pid>: whether that process runs; one that ended but is not yet waited for does not.
alive() {
  local state
  state="$(ps -o stat= -p "$1" 2>/dev/null)" || return 1
  [[ -n $state && $state != *Z* ]]
}

# <seconds> <pid>: whether that process ends within that time.
wait_gone() {
  local ticks=$(($1 * 5))
  while alive "$2"; do
    ((ticks-- > 0)) || return 1
    sleep 0.2
  done
}

# <seconds>: that time in words.
duration() {
  if (($1 >= 3600)); then
    printf '%d 小时 %d 分' $(($1 / 3600)) $(($1 % 3600 / 60))
  elif (($1 >= 60)); then
    printf '%d 分 %d 秒' $(($1 / 60)) $(($1 % 60))
  else
    printf '%d 秒' "$1"
  fi
}

# Sets config_host and config_key from the config file, which is read, never run.
read_config() {
  local line value
  [[ -f $config ]] || return 0
  while IFS= read -r line || [[ -n $line ]]; do
    line="$(trim "${line%$'\r'}")"
    case $line in
      export[[:space:]]*) line="$(trim "${line#export}")" ;;
    esac
    case $line in
      CM_RV_HOST=* | CM_RV_KEY=*) ;;
      *) continue ;;
    esac
    value="$(trim "${line#*=}")"
    case $value in
      \"*)
        value="${value#\"}"
        value="${value%%\"*}"
        ;;
      \'*)
        value="${value#\'}"
        value="${value%%\'*}"
        ;;
      *) value="$(trim "${value%%[[:space:]]#*}")" ;;
    esac
    case $line in
      CM_RV_HOST=*) config_host=$value ;;
      *) config_key=$value ;;
    esac
  done <"$config"
}

load_settings() {
  read_config
  host="${CM_RV_HOST:-$config_host}"
  key="${CM_RV_KEY:-$config_key}"
  [[ -n $host && -n $key ]] ||
    fail "缺少连接设置：在环境变量里给出 CM_RV_HOST=用户名@Windows电脑地址 和 CM_RV_KEY=SSH钥匙路径，或把这两行写进 ${config}。"
  case $key in
    "~") key=$HOME ;;
    "~/"*) key="$HOME/${key#"~/"}" ;;
  esac
  [[ -f $key ]] || fail "找不到 SSH 钥匙：$key"
  export CM_RV_HOST="$host" CM_RV_KEY="$key"
}

check_program() {
  [[ -f $program && -x $program ]] ||
    fail "找不到开发版 App：${program}。先运行 scripts/remote-app/remote-app.sh build（可用 CARGO_TARGET_DIR 指定构建目录）"
  real="$(real_path "$program")"
  case $real in
    *.app/Contents/MacOS/*)
      fail "$real 是 App 包里的程序（多半是安装版），它不认 CM_* 设置。请用 build 构建的开发版。"
      ;;
  esac
  local folder helpers
  for folder in "$(dirname "$program")" "$(dirname "$real")"; do
    helpers="$folder/desktop-helper.noindex"
    if [[ -e $helpers || -L $helpers ]]; then
      fail "发现 ${helpers}：远程模式下 Claude Desktop／Chrome 窗口在 App 进程里打开，请先删掉这个文件夹再运行。"
    fi
  done
  if pgrep -f "^$(regex_quote "$real")( |\$)" >/dev/null; then
    fail "已经有一个远程 App 在运行"
  fi
}

# The version in the workspace's Cargo.toml.
workspace_version() {
  awk '
    /^[[:space:]]*\[/ { inside = ($0 ~ /^[[:space:]]*\[workspace\.package\]/); next }
    inside && /^[[:space:]]*version[[:space:]]*=/ { sub(/^[^"]*"/, ""); sub(/".*/, ""); print; exit }
  ' "$root/Cargo.toml"
}

deploy_relay() {
  local deploy="${CM_RV_DEPLOY:-$root/scripts/remote-app/deploy-relay.sh}"
  [[ -x $deploy ]] || fail "找不到部署脚本：$deploy"
  say "正在把转发程序部署到 Windows……"
  exe="$("$deploy" </dev/null)" || fail "部署转发程序失败"
  exe="${exe//$'\r'/}"
  [[ -n $exe && $exe != *$'\n'* ]] || fail "部署转发程序失败：部署脚本没有输出唯一一行程序路径"
}

make_home() {
  local name bytes
  home="$(mktemp -d /tmp/cmra.XXXXXX)"
  chmod 700 "$home"
  mkdir -m 700 "$home/run"
  for name in daemon.pid daemon.lock; do
    if [[ -e $home/run/$name || -L $home/run/$name ]]; then
      fail "数据文件夹里有 $home/run/${name}：用过本机后台服务的文件夹不能用来连 Windows"
    fi
  done
  sock="$home/run/cm.sock"
  bytes="$(printf '%s' "$sock" | wc -c | tr -d ' ')"
  ((bytes <= 103)) || fail "套接字路径太长（$bytes 字节，上限 103）：$sock"
  : >"$home/ssh.err"
}

# From here on, new_errors and last_errors tell what ssh writes to its error output.
mark_errors() { err_mark="$(wc -c <"$home/ssh.err" | tr -d ' ')"; }
new_errors() { tail -c "+$((err_mark + 1))" "$home/ssh.err" | tr -d '\r'; }

# The last two lines of new_errors, on one line.
last_errors() {
  local text
  text="$(trim "$(new_errors | tail -n 2 | tr '\n' ' ')")"
  printf '%s' "${text:-没有错误输出}"
}

# <PowerShell lines>: runs them on the PC in one SSH session and prints the last line of the
# answer. Windows' SSH server hands the command to PowerShell inside double quotes, so the
# scripts use single quotes only.
remote() {
  "${ssh[@]}" "$host" "$(tr '\n' ' ' <<<"$1")" </dev/null 2>>"$home/ssh.err" | tr -d '\r' | tail -1
}

# Sets port to one in 20000-39999 that nothing listens on and that Windows does not keep for
# itself (netsh's excluded port ranges, which Hyper-V and others widen at times).
pick_port() {
  local answer token candidate free tries
  mark_errors
  answer="$(remote "$pick_script")" || true
  [[ $answer == "taken "* ]] || fail "查不到 Windows 上哪些端口能用：$(new_errors | tail -1)"
  for tries in $(seq 1 200); do
    candidate=$((20000 + RANDOM % 20000))
    free=1
    for token in $KNOWN_EXCLUDED ${answer#taken }; do
      case $token in
        "" | *[!0-9-]* | -* | *-) continue ;;
        *-*)
          if ((candidate >= ${token%-*} && candidate <= ${token#*-})); then
            free=""
            break
          fi
          ;;
        *)
          if ((candidate == token)); then
            free=""
            break
          fi
          ;;
      esac
    done
    if [[ -n $free ]]; then
      port=$candidate
      return 0
    fi
  done
  fail "找不到空闲端口。"
}

# Starts ssh, which runs the relay on $port: what it prints comes on fd 3, its input is fd 4.
open_relay() {
  mark_errors
  rm -f "$home/in" "$home/out"
  mkfifo "$home/in" "$home/out"
  "${ssh[@]}" -o ServerAliveInterval=5 -o ServerAliveCountMax=3 \
    -o ExitOnForwardFailure=yes -o StreamLocalBindUnlink=yes \
    -L "$sock:127.0.0.1:$port" "$host" \
    "& $(ps_quote "$exe") --listen 127.0.0.1:$port; exit \$LASTEXITCODE" \
    <"$home/in" >"$home/out" 2>>"$home/ssh.err" &
  ssh_pid=$!
  exec 4>"$home/in" 3<"$home/out"
}

# <version>: the Windows service's, compared with this build's.
note_versions() {
  [[ $1 != "$daemon_version" ]] || return 0
  daemon_version=$1
  say "Windows 上的后台服务版本 ${daemon_version}，本机开发版 $mac_version"
  if [[ $daemon_version != "$mac_version" ]]; then
    say "注意：版本不同，界面可能连不上或提示版本不符。"
  fi
}

# Reads what the relay prints until it listens (0) or finds its port taken (1); fails otherwise.
await_relay() {
  local line got since
  while :; do
    line=""
    got=0
    since=$SECONDS
    IFS= read -r -t 60 line <&3 || got=$?
    line="${line%$'\r'}"
    if [[ -n $line ]]; then
      printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$line" >>"$home/relay.log"
      case $line in
        "DAEMON "*) note_versions "${line#DAEMON }" ;;
        "LISTENING "*) return 0 ;;
        NO_DAEMON) fail "Windows 上的 Claude Manager 后台服务没在运行。先在 Windows 上打开 Claude Manager，再运行一次。" ;;
        PORT_BUSY) return 1 ;;
      esac
    fi
    if ((got == 0)); then
      continue
    fi
    if ((SECONDS - since >= 60)); then
      fail "SSH 连接或转发程序出错：60 秒内没有回应（$(last_errors)）"
    fi
    stop_ssh
    if [[ $ssh_status == 6 ]]; then
      fail "Windows 上的后台服务版本不同（${daemon_version:-未知}），不连"
    fi
    fail "SSH 连接或转发程序出错：$(last_errors)"
  done
}

# Ends the relay: the end of its input, then up to 15 s for ssh to finish before it is stopped.
stop_ssh() {
  exec 4>&- 3<&-
  [[ -n $ssh_pid ]] || return 0
  ssh_forced=""
  if ! wait_gone 15 "$ssh_pid"; then
    ssh_forced=1
    kill -TERM "$ssh_pid" 2>/dev/null || true
    wait_gone 3 "$ssh_pid" || kill -KILL "$ssh_pid" 2>/dev/null || true
  fi
  ssh_status=0
  wait "$ssh_pid" 2>/dev/null || ssh_status=$?
  ssh_pid=""
  rm -f "$home/in" "$home/out" "$sock"
}

# Starts the relay; when its port turns out taken, once more on another port after a pause. Never
# more: the SSH server holds back after failed connections.
connect() {
  say "正在连接 Windows……"
  pick_port
  open_relay
  if await_relay; then return 0; fi
  stop_ssh
  say "Windows 上的端口 ${port} 被占用或被系统保留，${retry_wait} 秒后换一个端口重试一次。"
  sleep "$retry_wait"
  pick_port
  open_relay
  await_relay || fail "Windows 上的端口 ${port} 也被占用或被系统保留（已经重试过一次）"
}

start_app() {
  (
    for name in $(env | sed -n 's/^\(CM_[A-Za-z0-9_]*\)=.*/\1/p'); do
      if [[ $name != CM_LOG ]]; then unset "$name"; fi
    done
    export CM_PROFILE=dev CM_HOME="$home" CM_REMOTE_DAEMON=1
    exec "$real"
  ) </dev/null >"$home/app.out" 2>&1 3<&- 4>&- &
  app_pid=$!
  app_started=$SECONDS
}

save_logs() {
  local name
  logs="$HOME/Library/Logs/cm-remote-app/$stamp"
  [[ ! -e $logs ]] || logs="$logs-$$"
  mkdir -p "$logs"
  if [[ -d $home/logs ]]; then cp -R "$home/logs" "$logs/"; fi
  for name in app.out ssh.err relay.log; do
    if [[ -f $home/$name ]]; then cp "$home/$name" "$logs/"; fi
  done
}

summary() {
  if [[ -n $app_started ]]; then
    say "App 运行了 $(duration $((SECONDS - app_started)))"
  else
    say "用时 $(duration $((SECONDS - started)))"
  fi
  say "Windows 上的后台服务版本：${daemon_version:-未知}"
  say "结束：$ended"
  if [[ $ssh_status == 0 ]]; then
    say "Windows 上的转发程序已退出"
  elif [[ -n $ssh_forced ]]; then
    say "转发程序没有按时退出，已强制结束 SSH（退出状态 ${ssh_status}）"
  elif [[ -n $ssh_status ]]; then
    say "SSH 以退出状态 $ssh_status 结束"
  fi
  say "日志在 $logs"
}

cleanup() {
  local status=$?
  set +e
  trap '' INT TERM HUP
  [[ -z $cleaned && -n $home ]] || return 0
  cleaned=1
  if [[ -n $app_pid ]]; then
    if alive "$app_pid"; then
      say "正在关闭 App……"
      kill -TERM "$app_pid" 2>/dev/null
      wait_gone 10 "$app_pid" || kill -KILL "$app_pid" 2>/dev/null
    fi
    wait "$app_pid" 2>/dev/null
  fi
  stop_ssh
  if [[ -n $drain_pid ]]; then
    wait_gone 3 "$drain_pid" || kill "$drain_pid" 2>/dev/null
    wait "$drain_pid" 2>/dev/null
  fi
  rm -f "$sock" "$home/in" "$home/out"
  save_logs
  rm -rf "$home"
  [[ -n $ended ]] || ended="脚本出错（退出状态 ${status}）"
  summary
}

run() {
  local ssh_lost="" app_status=0
  trap cleanup EXIT
  trap 'ended="被 Ctrl-C 中断"; exit 130' INT
  trap 'ended="收到结束信号"; exit 143' TERM HUP
  started=$SECONDS
  stamp="$(date +%Y%m%d-%H%M%S)"
  case $retry_wait in '' | *[!0-9]*) retry_wait=5 ;; esac
  load_settings
  check_program
  mac_version="$(workspace_version || true)"
  mac_version="${mac_version:-未知}"
  deploy_relay
  make_home
  ssh=("${CM_RV_SSH:-ssh}" -i "$key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15
    -o ControlPath=none)
  connect
  # From here on the relay's output only goes to its log, so the relay never waits on a full pipe.
  cat <&3 >>"$home/relay.log" 3<&- 4>&- &
  drain_pid=$!
  exec 3<&-
  start_app
  say "已连上 Windows（端口 ${port}）。开发版 App 已启动；退出 App 即断开。"
  while alive "$app_pid"; do
    if [[ -z $ssh_lost ]] && ! alive "$ssh_pid"; then
      ssh_lost=1
      say "SSH 连接断了；App 会提示连不上，退出 App 即可收尾。"
    fi
    sleep 1
  done
  wait "$app_pid" || app_status=$?
  app_pid=""
  if ((app_status == 0)); then ended="App 退出"; else ended="App 退出（退出状态 ${app_status}）"; fi
  exit "$app_status"
}

if (($# > 1)); then
  usage >&2
  exit 2
fi
case "${1:-}" in
  "") run ;;
  build) build ;;
  -h | --help) usage ;;
  *)
    usage >&2
    exit 2
    ;;
esac
