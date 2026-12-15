#!/bin/bash
# Checks a built app's remote mode on this Mac alone, against stand-in background services on
# its socket. With CM_REMOTE_DAEMON it must never start a background service, never ask one to
# stop, and use only a production one; the same app without the setting must start and
# replace one, which shows that the checks can fail.
#
# Usage: scripts/remote-app/test/app-safety.sh <built claude-manager program>
#
# Each case opens the app's window for about ten seconds, in a data folder of its own under
# /tmp; nothing else on this Mac is touched.
set -u

program=${1:?usage: app-safety.sh <built claude-manager program>}
here=$(cd "$(dirname "$0")" && pwd)
wait_seconds=${CM_SAFETY_WAIT:-12}
failures=0
homes=()

# Stops what is left; the data folders stay behind only when a check failed.
cleanup() {
    for home in ${homes[@]+"${homes[@]}"}; do
        pkill -f "$home/" 2>/dev/null
        [ "$failures" -eq 0 ] && rm -rf "$home"
    done
}
trap cleanup EXIT

# run_case <name> <remote: 1 or 0> <socket: absent, stale, silent, dev or outdated>
# Leaves what happened in $launched, $asked and $log.
run_case() {
    local name=$1 remote=$2 socket=$3 home fake="" app
    home=$(mktemp -d /tmp/cmsafe.XXXXXX)
    homes+=("$home")
    mkdir -m 700 "$home/run"
    printf '#!/bin/sh\n: > "$0.launched"\nexec sleep 30\n' >"$home/daemon-stand-in"
    chmod 755 "$home/daemon-stand-in"
    case $socket in
        absent) ;;
        stale)
            python3 -c 'import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])' \
                "$home/run/cm.sock"
            ;;
        *)
            python3 "$here/fake-daemon.py" "$home/run/cm.sock" "$socket" "$home/asked.log" &
            fake=$!
            for _ in 1 2 3 4 5 6 7 8 9 10; do
                [ -S "$home/run/cm.sock" ] && break
                sleep 0.2
            done
            ;;
    esac
    if [ "$remote" = 1 ]; then
        env CM_PROFILE=dev CM_HOME="$home" CM_DAEMON_BIN="$home/daemon-stand-in" \
            CM_REMOTE_DAEMON=1 "$program" >"$home/app.out" 2>&1 &
    else
        env -u CM_REMOTE_DAEMON CM_PROFILE=dev CM_HOME="$home" \
            CM_DAEMON_BIN="$home/daemon-stand-in" "$program" >"$home/app.out" 2>&1 &
    fi
    app=$!
    sleep "$wait_seconds"
    # Any process started from this data folder besides the stand-in services set up here.
    others=$(pgrep -fl "$home/" | grep -v -e "fake-daemon.py" -e "$program" || true)
    kill "$app" 2>/dev/null
    wait "$app" 2>/dev/null
    if [ -n "$fake" ]; then
        kill "$fake" 2>/dev/null
        wait "$fake" 2>/dev/null
    fi
    pkill -f "$home/daemon-stand-in" 2>/dev/null
    launched=no
    [ -e "$home/daemon-stand-in.launched" ] && launched=yes
    asked=$(grep -o '"method":"[^"]*"' "$home/asked.log" 2>/dev/null | sed 's/"method":"\(.*\)"/\1/' | sort -u | tr '\n' ' ')
    log=$(cat "$home"/logs/gui* 2>/dev/null)
    printf '%-34s launched=%-3s asked=[%s]\n' "$name" "$launched" "$asked"
    if [ -n "$others" ]; then
        printf '  started besides: %s\n' "$others"
        launched=yes
    fi
}

check() { # <what> <condition...>
    local what=$1
    shift
    if "$@"; then
        printf '  ok    %s\n' "$what"
    else
        printf '  FAIL  %s\n' "$what"
        failures=$((failures + 1))
    fi
}

has_log() { grep -q -- "$1" <<<"$log"; }
asked_for() { [[ " $asked " == *" $1 "* ]]; }

[ -x "$program" ] || { echo "no program at $program" >&2; exit 2; }
command -v python3 >/dev/null || { echo "python3 is needed" >&2; exit 2; }

run_case "remote, no socket" 1 absent
check "starts no background service" [ "$launched" = no ]
check "says it can't reach one" has_log "could not reach the background service"

run_case "remote, socket left behind" 1 stale
check "starts no background service" [ "$launched" = no ]
check "says it can't reach one" has_log "could not reach the background service"

run_case "remote, service that never answers" 1 silent
check "starts no background service" [ "$launched" = no ]
check "asks it nothing" [ -z "$asked" ]

run_case "remote, development service" 1 dev
check "starts no background service" [ "$launched" = no ]
check "asks it nothing" [ -z "$asked" ]
check "says it can't reach one" has_log "could not reach the background service"

run_case "remote, outdated busy production" 1 outdated
check "starts no background service" [ "$launched" = no ]
check "never asks it to stop" eval '! asked_for system.shutdown'
# The stand-in never answers it, which leaves the app connecting.
check "uses it as it is" asked_for events.subscribe

run_case "control: no socket" 0 absent
check "without the setting it starts one" [ "$launched" = yes ]

run_case "control: outdated busy production" 0 outdated
check "without the setting it asks it to stop" asked_for system.shutdown

if [ "$failures" -eq 0 ]; then
    echo "all checks passed"
else
    echo "$failures check(s) failed"
    exit 1
fi
