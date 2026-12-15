#!/usr/bin/env bash
# Tests remote-app.sh on this Mac without reaching any other computer: ssh is fake-ssh.py, the
# deploy script and the app are stand-ins, and every run gets a temporary HOME of its own.
#
# Usage: scripts/remote-app/test/local-test.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd -P)"
script="$(cd "$here/.." && pwd -P)/remote-app.sh"
fake_ssh="$here/fake-ssh.py"
work="$(mktemp -d "${TMPDIR:-/tmp}/cmra-test.XXXXXX")"
work="$(cd "$work" && pwd -P)"
stub="$work/bin/claude-manager"
quoted_exe="C:\\fake\\o'brien\\relay.exe"
echo_pid="" bg_pid="" name="" current="" current_failed="" rc=0 passed=0 failed=0
run_env=()

regex_quote() { printf '%s' "$1" | sed 's/[][\.*^$+?(){}|]/\\&/g'; }
stub_pattern="^$(regex_quote "$stub")( |\$)"
fake_pattern="$(regex_quote "$fake_ssh")"

finish() {
  if [[ -n $bg_pid ]]; then kill -TERM "$bg_pid" 2>/dev/null || true; fi
  pkill -f "$stub_pattern" 2>/dev/null || true
  pkill -f "$fake_pattern" 2>/dev/null || true
  if [[ -n $echo_pid ]]; then
    { kill "$echo_pid" && wait "$echo_pid"; } 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap finish EXIT

homes() { ls -d /tmp/cmra.* 2>/dev/null || true; }
initial_homes="$(homes)"

mkdir -p "$work/bin"
: >"$work/key"
cat >"$stub" <<'STUB'
#!/bin/bash
# Stands in for the app: notes the settings it was given, then runs for a while.
{
  echo "remote=${CM_REMOTE_DAEMON:-}"
  echo "profile=${CM_PROFILE:-}"
  echo "home=${CM_HOME:-}"
  echo "log=${CM_LOG:-}"
  echo "others=$(env | sed -n 's/^\(CM_[A-Za-z0-9_]*\)=.*/\1/p' |
    grep -v -x -e CM_REMOTE_DAEMON -e CM_PROFILE -e CM_HOME -e CM_LOG | tr '\n' ' ')"
  if [[ -n ${CM_HOME:-} && -S $CM_HOME/run/cm.sock ]]; then echo "socket=yes"; else echo "socket=no"; fi
  if [[ -n ${STUB_ECHO:-} ]]; then echo "echo=$(python3 "$STUB_ECHO" "$CM_HOME/run/cm.sock" 2>&1)"; fi
} >"$STUB_OUT.tmp"
mv "$STUB_OUT.tmp" "$STUB_OUT"
# Its command line starts with its own path, like the real program's.
exec -a "$0" /bin/sleep "${STUB_SLEEP:-2}"
STUB
chmod +x "$stub"

cat >"$work/deploy" <<'DEPLOY'
#!/bin/sh
# Stands in for deploy-relay.sh: copies nothing, prints the path the relay would have.
printf 'host=%s key=%s\n' "${CM_RV_HOST:-}" "${CM_RV_KEY:-}" >>"$FAKE_DEPLOY_LOG"
[ -n "${CM_RV_HOST:-}" ] || { echo "fake deploy: no CM_RV_HOST" >&2; exit 1; }
printf '%s\r\n' "$FAKE_EXE"
DEPLOY
chmod +x "$work/deploy"

cat >"$work/echo-server.py" <<'PY'
import socket, sys, threading

def serve(connection):
    with connection:
        while True:
            data = connection.recv(65536)
            if not data:
                return
            connection.sendall(data)

server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(sys.argv[1])
server.listen(8)
while True:
    connection, _ = server.accept()
    threading.Thread(target=serve, args=(connection,), daemon=True).start()
PY
cat >"$work/echo-client.py" <<'PY'
import socket, sys

client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
client.settimeout(5)
client.connect(sys.argv[1])
client.sendall(b"ping")
client.shutdown(socket.SHUT_WR)
reply = b""
while True:
    chunk = client.recv(64)
    if not chunk:
        break
    reply += chunk
print(reply.decode())
PY

# <seconds> <command...>: waits until the command succeeds.
wait_until() {
  local ticks=$(($1 * 5))
  shift
  until "$@"; do
    ((ticks-- > 0)) || return 1
    sleep 0.2
  done
}

python3 "$work/echo-server.py" "$work/echo.sock" </dev/null >/dev/null 2>&1 &
echo_pid=$!
wait_until 10 test -S "$work/echo.sock" || { echo "the echo server did not start" >&2; exit 1; }

# <name> [--no-host | --no-key] [NAME=value...]: sets run_env, the whole environment of one run.
prepare() {
  name=$1
  shift
  mkdir -p "$work/home-$name"
  run_env=(PATH="$PATH" HOME="$work/home-$name" LANG=en_US.UTF-8 TMPDIR="${TMPDIR:-/tmp}"
    CM_RV_SSH="$fake_ssh" CM_RV_DEPLOY="$work/deploy" CARGO_TARGET_DIR="$work/target"
    CM_RA_PROGRAM="$stub" STUB_OUT="$work/$name.seen" FAKE_EXE='C:\fake\relay.exe'
    FAKE_DEPLOY_LOG="$work/$name.deploy" FAKE_SSH_CALLS="$work/$name.calls")
  case ${1:-} in
    --no-host) shift ;;
    --no-key)
      shift
      run_env+=(CM_RV_HOST=tester@example.invalid)
      ;;
    *) run_env+=(CM_RV_HOST=tester@example.invalid CM_RV_KEY="$work/key") ;;
  esac
  if (($# > 0)); then run_env+=("$@"); fi
}

# As prepare; runs remote-app.sh to its end: its output in <name>.out, its status in rc.
run_app() {
  prepare "$@"
  rc=0
  env -i "${run_env[@]}" /bin/bash "$script" </dev/null >"$work/$name.out" 2>&1 || rc=$?
}

# As run_app, in the background: bg_pid is its process.
start_bg() {
  prepare "$@"
  env -i "${run_env[@]}" /bin/bash "$script" </dev/null >"$work/$name.out" 2>&1 &
  bg_pid=$!
}

# Shows the output of the last scenario's runs if one of its checks failed.
finish_scenario() {
  local out
  if [[ -n $current_failed ]]; then
    for out in "$work/$current"*.out; do
      [[ -f $out ]] || continue
      printf '    --- %s\n' "$(basename "$out")"
      sed 's/^/    | /' "$out"
    done
  fi
  current_failed=""
}

# <name> <title>
begin() {
  finish_scenario
  current=$1
  printf '\n%s\n' "$2"
}

# <what> <command...>
check() {
  local what=$1
  shift
  if "$@"; then
    passed=$((passed + 1))
    printf '  ok    %s\n' "$what"
  else
    failed=$((failed + 1))
    current_failed=1
    printf '  FAIL  %s\n' "$what"
  fi
}

status_is() { [[ $rc == "$1" ]]; }
says() { grep -qF -- "$2" "$work/$1.out"; }
saw() { grep -qxF -- "$2" "$work/$1.seen" 2>/dev/null; }
app_not_started() { [[ ! -e $work/$1.seen ]]; }
has_line() { grep -qxF -- "$2" "$1" 2>/dev/null; }

# <name> <kind> <count>: whether ssh was started that many times for that (pick: the question
# which ports are taken; relay: the relay).
calls() {
  local count=0
  if [[ -f $work/$1.calls ]]; then count="$(awk -v kind="$2" '$2 == kind' "$work/$1.calls" | wc -l | tr -d ' ')"; fi
  [[ $count == "$3" ]]
}

# <name> <seconds>: whether the second question about ports came at least that long after the
# first relay ended.
waited() {
  awk -v least="$2" '$2 == "relay" && !relay { relay = $1 } $2 == "pick" { picks++; if (picks == 2) second = $1 }
    END { exit !(relay && second && second - relay >= least) }' "$work/$1.calls"
}

# <name> <low> <ports...>: whether every relay was asked to listen on a port from <low> up, none of
# the ports named.
relay_port() {
  local name=$1 low=$2
  shift 2
  awk -v low="$low" -v avoid=" $* " '$2 == "relay" { seen = 1; if ($4 < low || index(avoid, " " $4 " ")) bad = 1 }
    END { exit !(seen && !bad) }' "$work/$name.calls"
}

# <name> <file> [<text>]: whether the run's kept logs have that file (holding that text).
logged() {
  local folder
  for folder in "$work/home-$1/Library/Logs/cm-remote-app/"*; do
    [[ -f $folder/$2 ]] || continue
    if [[ $# -lt 3 ]] || grep -qF -- "$3" "$folder/$2"; then return 0; fi
  done
  return 1
}

# <name>: whether the data folder the app was given is gone.
home_removed() {
  local home
  home="$(sed -n 's/^home=//p' "$work/$1.seen" 2>/dev/null)"
  [[ $home == /tmp/cmra.* && ! -e $home ]]
}

# Whether no stand-in app or fake ssh still runs and no new data folder is left.
nothing_left() {
  ! pgrep -f "$stub_pattern" >/dev/null && ! pgrep -f "$fake_pattern" >/dev/null &&
    [[ "$(homes)" == "$initial_homes" ]]
}

begin ok "A normal run, with a connection through the tunnel"
run_app ok STUB_ECHO="$work/echo-client.py" FAKE_RELAY_TARGET="$work/echo.sock" \
  CM_LOG=debug CM_FOO=leak
check "exits 0 once the app has exited" status_is 0
check "the app gets CM_REMOTE_DAEMON=1" saw ok remote=1
check "the app gets CM_PROFILE=dev" saw ok profile=dev
check "the app keeps CM_LOG" saw ok log=debug
check "no other CM_* variable reaches the app" saw ok others=
check "the socket is \$CM_HOME/run/cm.sock while the app runs" saw ok socket=yes
check "bytes go both ways through the socket" saw ok echo=ping
check "data folder and socket removed" home_removed ok
check "nothing left behind" nothing_left
check "one question about ports, then one relay" calls ok pick 1
check "one relay" calls ok relay 1
check "the deploy script gets host and key" has_line "$work/ok.deploy" "host=tester@example.invalid key=$work/key"
check "ssh options of the question" logged ok ssh.err "options: -i $work/key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15 -o ControlPath=none"
check "ssh options of the relay" logged ok ssh.err "options: -i $work/key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=15 -o ControlPath=none -o ServerAliveInterval=5 -o ServerAliveCountMax=3 -o ExitOnForwardFailure=yes -o StreamLocalBindUnlink=yes"
check "ssh host" logged ok ssh.err "host=tester@example.invalid"
check "the relay program is the deploy script's" logged ok ssh.err 'exe=C:\fake\relay.exe'
check "the relay's output is kept" logged ok relay.log "LISTENING 127.0.0.1:"
check "the app's output is kept" logged ok app.out
check "reports both versions" says ok "Windows 上的后台服务版本 0.0.0-fake，本机开发版 "
check "warns that they differ" says ok "版本不同"
check "the relay ended by itself" says ok "Windows 上的转发程序已退出"
check "says where the logs are" says ok "日志在 $work/home-ok/Library/Logs/cm-remote-app/"

begin no-daemon "No background service on Windows"
run_app no-daemon FAKE_RELAY=no_daemon
check "fails" status_is 1
check "says how to fix it" says no-daemon "Windows 上的 Claude Manager 后台服务没在运行。先在 Windows 上打开 Claude Manager，再运行一次。"
check "no retry" calls no-daemon relay 1
check "the app is not started" app_not_started no-daemon
check "the relay's output is kept" logged no-daemon relay.log "NO_DAEMON"
check "nothing left behind" nothing_left

begin busy-once "Port taken the first time; a quote in the relay's path"
run_app busy-once FAKE_RELAY=port_busy_once CM_RA_RETRY_WAIT=1 FAKE_EXE="$quoted_exe"
check "succeeds" status_is 0
check "says the port is taken" says busy-once "被占用或被系统保留，1 秒后换一个端口重试一次。"
check "asks which ports are taken again" calls busy-once pick 2
check "exactly one retry" calls busy-once relay 2
check "waits before the retry" waited busy-once 1
check "the app is started" saw busy-once remote=1
check "PowerShell quoting keeps the quote" logged busy-once ssh.err "exe=$quoted_exe"
check "nothing left behind" nothing_left

begin busy-default "Port taken the first time, with the default wait"
run_app busy-default FAKE_RELAY=port_busy_once
check "succeeds" status_is 0
check "exactly one retry" calls busy-default relay 2
check "waits 5 s" waited busy-default 5
check "nothing left behind" nothing_left

begin taken "Ports Windows keeps or uses are avoided"
run_app taken FAKE_TAKEN="20000-29999 30001 30002"
check "succeeds" status_is 0
check "picks a free port" relay_port taken 30000 30001 30002
check "nothing left behind" nothing_left

begin known "The range Windows is known to keep is avoided even when the PC leaves it out"
run_app known FAKE_TAKEN="20000-23419 23620-39999"
check "fails" status_is 1
check "finds no free port" says known "找不到空闲端口。"
check "no relay" calls known relay 0
check "nothing left behind" nothing_left

begin full "No free port"
run_app full FAKE_TAKEN="20000-39999"
check "fails" status_is 1
check "says so" says full "找不到空闲端口。"
check "no relay" calls full relay 0
check "nothing left behind" nothing_left

begin protocol "The background service speaks another protocol"
run_app protocol FAKE_RELAY=protocol_differs
check "fails" status_is 1
check "says the versions differ" says protocol "Windows 上的后台服务版本不同（9.9.9），不连"
check "no retry" calls protocol relay 1
check "the app is not started" app_not_started protocol
check "nothing left behind" nothing_left

begin busy-always "Port taken every time"
run_app busy-always FAKE_RELAY=port_busy CM_RA_RETRY_WAIT=2
check "fails" status_is 1
check "gives up after one retry" says busy-always "也被占用或被系统保留（已经重试过一次）"
check "exactly one retry" calls busy-always relay 2
check "waits before the retry" waited busy-always 2
check "the app is not started" app_not_started busy-always
check "nothing left behind" nothing_left

begin ssh-fail "ssh cannot connect"
run_app ssh-fail FAKE_RELAY=ssh_fail CM_RA_RETRY_WAIT=1
check "fails" status_is 1
check "says the ports could not be asked about" says ssh-fail "查不到 Windows 上哪些端口能用："
check "in ssh's words" says ssh-fail "Connection refused"
check "no retry" calls ssh-fail pick 1
check "no relay" calls ssh-fail relay 0
check "nothing left behind" nothing_left

begin auth-fail "ssh login refused"
run_app auth-fail FAKE_RELAY=auth_fail CM_RA_RETRY_WAIT=1
check "fails" status_is 1
check "shows ssh's error" says auth-fail "Permission denied"
check "no retry" calls auth-fail pick 1
check "nothing left behind" nothing_left

begin relay-ssh-fail "ssh fails when it starts the relay"
run_app relay-ssh-fail FAKE_RELAY=relay_ssh_fail CM_RA_RETRY_WAIT=1
check "fails" status_is 1
check "shows ssh's error" says relay-ssh-fail "SSH 连接或转发程序出错："
check "in ssh's words" says relay-ssh-fail "Connection refused"
check "no retry" calls relay-ssh-fail relay 1
check "the app is not started" app_not_started relay-ssh-fail
check "nothing left behind" nothing_left

begin drop "The connection dies while the app runs; the environment beats the config file"
mkdir -p "$work/home-drop/.config/cm-remote-view"
echo "CM_RV_HOST=other@example.invalid" >"$work/home-drop/.config/cm-remote-view/config"
run_app drop FAKE_RELAY=drop STUB_SLEEP=4
check "exits 0 once the app has exited" status_is 0
check "says the connection is lost" says drop "SSH 连接断了；App 会提示连不上，退出 App 即可收尾。"
check "reports ssh's status" says drop "SSH 以退出状态 255 结束"
check "no reconnect" calls drop relay 1
check "CM_RV_HOST from the environment wins" logged drop ssh.err "host=tester@example.invalid"
check "nothing left behind" nothing_left

begin guard "A second run while one runs; then the first is told to stop"
start_bg guard STUB_SLEEP=60
if wait_until 20 test -s "$work/guard.seen" && wait_until 10 pgrep -f "$stub_pattern" >/dev/null; then
  run_app guard-second
  check "the second run is refused" status_is 1
  check "says one is running" says guard-second "已经有一个远程 App 在运行"
  check "the second run deploys nothing" test ! -e "$work/guard-second.deploy"
else
  check "the first run starts its app" false
fi
kill -TERM "$bg_pid" 2>/dev/null || true
rc=0
wait "$bg_pid" || rc=$?
bg_pid=""
check "the first run exits 143" status_is 143
check "says why it ended" says guard "结束：收到结束信号"
check "it stops the app and removes the data folder" home_removed guard
check "the relay ended by itself" says guard "Windows 上的转发程序已退出"
check "nothing left behind" nothing_left

begin config "Settings from the config file"
mkdir -p "$work/home-config/.config/cm-remote-view" "$work/home-config/keys"
: >"$work/home-config/keys/id test"
cat >"$work/home-config/.config/cm-remote-view/config" <<'CONFIG'
# The Windows PC for scripts/remote-app/remote-app.sh

CM_RV_HOST=tester@example.invalid   # a comment
export CM_RV_KEY='~/keys/id test'
CONFIG
run_app config --no-host
check "succeeds" status_is 0
check "the deploy script gets host and key, ~ expanded" \
  has_line "$work/config.deploy" "host=tester@example.invalid key=$work/home-config/keys/id test"
check "ssh gets the key" logged config ssh.err "-i $work/home-config/keys/id test -o IdentitiesOnly=yes"
check "nothing left behind" nothing_left

begin no-host "No CM_RV_HOST anywhere"
run_app no-host --no-host
check "fails" status_is 1
check "says how to set it" says no-host "CM_RV_HOST=用户名@Windows电脑地址 和 CM_RV_KEY=SSH钥匙路径"
check "deploys nothing" test ! -e "$work/no-host.deploy"

begin no-key "No CM_RV_KEY anywhere"
run_app no-key --no-key
check "fails" status_is 1
check "says how to set it" says no-key "CM_RV_KEY=SSH钥匙路径"
check "deploys nothing" test ! -e "$work/no-key.deploy"

begin helpers "desktop-helper.noindex beside the program"
mkdir "$work/bin/desktop-helper.noindex"
run_app helpers
check "fails" status_is 1
check "names the folder and asks for it to go" says helpers \
  "发现 $work/bin/desktop-helper.noindex：远程模式下 Claude Desktop／Chrome 窗口在 App 进程里打开，请先删掉这个文件夹再运行。"
check "leaves the folder alone" test -d "$work/bin/desktop-helper.noindex"
check "the app is not started" app_not_started helpers
rmdir "$work/bin/desktop-helper.noindex"

begin missing "No program"
run_app missing CM_RA_PROGRAM="$work/nowhere/claude-manager"
check "fails" status_is 1
check "points at the build command" says missing \
  "找不到开发版 App：$work/nowhere/claude-manager。先运行 scripts/remote-app/remote-app.sh build"

begin bundle "A program inside an app bundle, reached through a link"
mkdir -p "$work/Some.app/Contents/MacOS"
cp "$stub" "$work/Some.app/Contents/MacOS/claude-manager"
ln -s "$work/Some.app/Contents/MacOS/claude-manager" "$work/bin/bundled"
run_app bundle CM_RA_PROGRAM="$work/bin/bundled"
check "is refused" status_is 1
check "says why" says bundle "是 App 包里的程序"
check "the app is not started" app_not_started bundle

begin usage "Arguments"
rc=0
/bin/bash "$script" --help >"$work/usage.out" 2>&1 || rc=$?
check "--help exits 0" status_is 0
check "--help shows the usage" says usage "用法："
rc=0
/bin/bash "$script" bogus >"$work/usage-bad.out" 2>&1 || rc=$?
check "an unknown argument exits 2" status_is 2
check "and shows the usage" says usage-bad "用法："

finish_scenario
printf '\n%d passed, %d failed\n' "$passed" "$failed"
((failed == 0))
