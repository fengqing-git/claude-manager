#!/bin/sh
# Puts a new app bundle in place once the app and its background service have quit, then starts
# it. An old bundle there stays until the new one reports that it runs; otherwise it comes back.
# Arguments: pids current staged backup marker version opener wait-seconds log fallback retire
# (pids: the processes to wait for, separated by spaces; each wait is at most wait-seconds;
# fallback: the app to open when the new one can't be put in place or doesn't start;
# retire: an app bundle to remove once the new one runs, or empty)
set -u
pids=$1 current=$2 staged=$3 backup=$4 marker=$5 version=$6 opener=$7 wait=$8 log=$9
fallback=${10} retire=${11}
exec >>"$log" 2>&1
staging=$(dirname "$staged")
case $retire in
*.app) ;;
*) retire= ;;
esac

say() { printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"; }

for pid in $pids; do
    tries=0
    while kill -0 "$pid" 2>/dev/null; do
        tries=$((tries + 1))
        if [ "$tries" -gt $((wait * 5)) ]; then
            say "process $pid did not quit; nothing was changed"
            rm -rf "$staging"
            "$opener" "$fallback"
            exit 1
        fi
        sleep 0.2
    done
done

# A leftover there would take the old app inside it, and restoring would put that folder in place.
if [ -e "$backup" ] || [ -L "$backup" ]; then
    say "an earlier copy is still at $backup; nothing was changed"
    rm -rf "$staging"
    "$opener" "$fallback"
    exit 1
fi

rm -f "$marker"
had_old=false
if [ -e "$current" ]; then
    if ! mv "$current" "$backup"; then
        say "could not move the old app aside; nothing was changed"
        rm -rf "$staging"
        "$opener" "$fallback"
        exit 1
    fi
    had_old=true
fi
if ! mv "$staged" "$current"; then
    say "could not put the new app in place; restoring the old one"
    if $had_old; then mv "$backup" "$current"; fi
    rm -rf "$staging"
    "$opener" "$fallback"
    exit 1
fi
rmdir "$staging" 2>/dev/null
say "installed $version; starting it"
"$opener" "$current"

tries=0
while [ "$tries" -lt $((wait * 5)) ]; do
    if [ "$(cat "$marker" 2>/dev/null)" = "$version" ]; then
        rm -rf "$backup"
        if [ -n "$retire" ] && ! rm -rf "$retire"; then
            say "could not remove $retire"
        fi
        say "the new app runs"
        exit 0
    fi
    sleep 0.2
    tries=$((tries + 1))
done

say "the new app did not start; restoring the old one"
failed="$current.failed"
rm -rf "$failed"
mv "$current" "$failed"
if $had_old; then mv "$backup" "$current"; fi
rm -rf "$failed"
"$opener" "$fallback"
exit 1
