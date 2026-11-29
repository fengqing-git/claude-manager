#!/bin/sh
# Starts (or stops) a throwaway sshd as the current user on 127.0.0.1 for the cm-ssh
# benchmark and tests. Everything lives under $BENCH_ROOT (default /private/tmp/cm-ssh-bench):
# a temp host key, a temp client key in authorized_keys, no PAM, the system sftp-server.
#
#   scripts/ssh-bench/sshd.sh start   # prints PORT=… KEY=… HOST_KEY=… PID=…
#   scripts/ssh-bench/sshd.sh stop    # kills that sshd by its pid file
#
# The user's own ~/.ssh, ssh-agent and known_hosts are never used.
set -eu

ROOT=${BENCH_ROOT:-/private/tmp/cm-ssh-bench}
ETC=$ROOT/etc

case ${1:-start} in
stop)
    if [ -f "$ETC/sshd.pid" ]; then
        kill "$(cat "$ETC/sshd.pid")" 2>/dev/null || true
        rm -f "$ETC/sshd.pid"
    fi
    exit 0
    ;;
start) ;;
*)
    echo "usage: $0 start|stop" >&2
    exit 2
    ;;
esac

mkdir -p "$ETC" "$ROOT/data"
chmod 700 "$ROOT" "$ETC"
[ -f "$ETC/host_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -C cm-bench-host -f "$ETC/host_ed25519"
[ -f "$ETC/client_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -C cm-bench-client -f "$ETC/client_ed25519"
cp "$ETC/client_ed25519.pub" "$ETC/authorized_keys"
chmod 600 "$ETC/authorized_keys"

if [ -f "$ETC/sshd.pid" ] && kill -0 "$(cat "$ETC/sshd.pid")" 2>/dev/null; then
    PORT=$(cat "$ETC/port")
else
    PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
    cat > "$ETC/sshd_config" <<CONFIG
Port $PORT
ListenAddress 127.0.0.1
HostKey $ETC/host_ed25519
AuthorizedKeysFile $ETC/authorized_keys
PidFile $ETC/sshd.pid
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
StrictModes no
MaxSessions 10
MaxStartups 100:30:200
Subsystem sftp /usr/libexec/sftp-server
LogLevel ERROR
CONFIG
    /usr/sbin/sshd -f "$ETC/sshd_config" -E "$ETC/sshd.log"
    echo "$PORT" > "$ETC/port"
    i=0
    while [ ! -f "$ETC/sshd.pid" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
fi

echo "PORT=$PORT"
echo "KEY=$ETC/client_ed25519"
echo "HOST_KEY=$ETC/host_ed25519.pub"
echo "PID=$(cat "$ETC/sshd.pid")"
echo "DATA=$ROOT/data"
