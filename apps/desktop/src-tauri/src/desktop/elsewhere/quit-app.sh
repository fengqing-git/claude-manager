# Quits an account's desktop app in its Linux the way quitting it there does, so that the
# Claude Manager app that shows it, on another computer or in another window, lets it go: its
# windows close and its session ends by itself. Google Chrome is asked as its Exit menu item
# asks it (SIGINT to its main process); Claude Desktop is stopped as the end of its session
# stops it (SIGTERM to everything it started). What does not stop is stopped harder, as the
# display program would. Then it waits for the session's display program to end.
#
# Usage: quit-app claude|chrome [proc] [dry]
#   proc: where processes are read (/proc); dry: only print the first signals. Both for tests.
# Exit: 0 the session ended, 3 none runs, 4 it still runs, 2 wrong usage.
set -u
app=${1:-}
proc=${2:-/proc}
dry=${3:-}
case $app in
chrome) folder=cm-chrome. ;;
claude) folder=cm-desktop. ;;
*) exit 2 ;;
esac
chrome=/opt/google/chrome/chrome
display=/usr/local/libexec/cm/cm-desktop-display

# The display programs of the app's sessions: this user's, run as "$display session", with the
# session's folder (made by mktemp, named for the app) after --dir. Anything that only mentions
# them, such as a shell running a command about them, is not one.
displays() {
    for entry in "$proc"/[0-9]*; do
        [ -O "$entry" ] || continue
        args=$(tr '\0' ' ' 2>/dev/null <"$entry/cmdline") || continue
        case $args in
        "$display session "*) ;;
        *) continue ;;
        esac
        case $app:$args in
        claude:*" --app chrome "*) continue ;;
        esac
        case $args in
        *" --dir "*/"$folder"*) printf '%s ' "${entry##*/}" ;;
        esac
    done
}

# Everything the display programs $1 started: they adopt what is orphaned, so all of it stays
# below them.
family() {
    roots=$1
    table=
    for entry in "$proc"/[0-9]*; do
        line=
        IFS= read -r line 2>/dev/null <"$entry/stat" || [ -n "$line" ] || continue
        # The command name in parentheses may hold anything: the parent follows the last ") ".
        rest=${line##*") "}
        set -f
        set -- $rest
        set +f
        [ $# -ge 2 ] && table="$table ${entry##*/}:$2"
    done
    members=" $roots "
    set -f
    grew=yes
    while [ -n "$grew" ]; do
        grew=
        for row in $table; do
            case $members in *" ${row%%:*} "*) continue ;; esac
            case $members in
            *" ${row#*:} "*)
                members="$members${row%%:*} "
                grew=yes
                ;;
            esac
        done
    done
    for pid in $members; do
        case " $roots " in *" $pid "*) ;; *) printf '%s ' "$pid" ;; esac
    done
    set +f
}

# Google Chrome's main processes among $1: its program, without the --type= of its helpers. An
# update replaces the file under a Chrome that is open, and Linux then says so after the name.
chrome_mains() {
    set -f
    for pid in $1; do
        case $(readlink "$proc/$pid/exe" 2>/dev/null) in
        "$chrome" | "$chrome (deleted)") ;;
        *) continue ;;
        esac
        args=$(tr '\0' ' ' 2>/dev/null <"$proc/$pid/cmdline") || continue
        case $args in *--type=*) ;; *) printf '%s ' "$pid" ;; esac
    done
    set +f
}

send() {
    signal=$1
    shift
    for pid in "$@"; do
        if [ -n "$dry" ]; then
            echo "$signal $pid"
        else
            kill -s "$signal" "$pid" 2>/dev/null
        fi
    done
}

running() {
    for pid in "$@"; do
        [ -d "$proc/$pid" ] && return 0
    done
    return 1
}

# Waits up to $1 seconds while one of the other arguments runs; true once all of them ended.
ended_within() {
    ticks=$(($1 * 4))
    shift
    while running "$@"; do
        [ "$ticks" -gt 0 ] || return 1
        ticks=$((ticks - 1))
        sleep 0.25
    done
}

sessions=$(displays)
[ -n "$sessions" ] || exit 3
started=$(family "$sessions")
if [ "$app" = chrome ]; then
    targets=$(chrome_mains "$started")
else
    targets=$started
fi
# Still starting, or already gone and its session about to end: asked again later.
[ -n "$targets" ] || exit 4
if [ "$app" = chrome ]; then
    send INT $targets
    [ -z "$dry" ] || exit 0
    if ! ended_within 8 $targets; then
        send TERM $targets
        ended_within 5 $targets || send KILL $(family "$sessions")
    fi
else
    send TERM $targets
    [ -z "$dry" ] || exit 0
    ended_within 5 $targets || send KILL $(family "$sessions")
fi
# The display program waits a while for an app that restarts itself before its session ends.
ended_within 40 $sessions || exit 4
