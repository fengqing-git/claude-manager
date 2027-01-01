# Installs exactly agy $version below $root/usr/local/lib/cm/agy, as root, and has it in use once
# it was seen to run. It touches nothing else.
#
# Told: root (empty but in tests), uid of the account's user, version, downloads (the address the
# packages are at), protocols (all that curl may speak), unpacked (what a package takes at most
# once unpacked) and packages (a line for each: machine, path below the address, bytes, SHA-512).
# Says and ends as Codex's installer does, from whom `common.sh` and `pieces.sh` are, before and
# after this: "bytes <received> <all>" every second, "unpacking" and "installed <version>".
# Exit 20: the disk has no room. Exit 21: there is no package for this machine. Exit 22: something
# is mounted where it goes. After any other failure another attempt may do better; it goes on
# where this one stopped, and the release in use stays the one that was.
set -u
umask 022
export LC_ALL=C
piece=4000000
spare=200000000
opt=$root/usr/local/lib/cm/agy
unpack=$opt/.unpack
work=
is_fetching=
lab=

fail() {
    echo "$1" >&2
    exit "${2:-1}"
}

# Ends the downloads: a worker either finds the mark or has left the number to end it by.
halt() {
    [ -n "$is_fetching" ] || return 0
    [ -e "$work/stop" ] || : >"$work/stop"
    for pid in "$work"/piece-*.pid; do
        [ ! -s "$pid" ] || kill "$(cat "$pid")"
    done 2>/dev/null
    wait
    is_fetching=
}
finish() {
    status=$?
    trap '' HUP INT PIPE TERM
    halt
    rm -rf "$unpack" ${lab:+"$lab"}
    exit "$status"
}

mounted=$(mounted_at "$(real "$opt")")
[ -z "$mounted" ] || fail "will not install agy: something is mounted at $mounted" 22
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 141' PIPE
trap 'exit 143' TERM

received() {
    # A piece may get its final name between its name being read and its size.
    for look in 1 2 3; do
        files=$(ls -ln "$work" 2>/dev/null) && break
    done
    printf '%s\n' "$files" |
        awk '$NF ~ /^piece-[0-9]+(\.part)?$/ { sum += $5 } END { printf "%.0f\n", sum }'
}
tell() {
    # Once nobody listens, nobody wants the rest either.
    echo "bytes $(received) $bytes" || exit 141
}

free_on() {
    df -Pk "$1" 2>/dev/null | awk 'NR == 2 { printf "%.0f\n", $4 * 1024 }'
}
need_room() {
    free=$(free_on "$opt")
    [ -n "$free" ] || free=$(free_on "$root/")
    need=$((bytes - $(received) + unpacked + spare))
    [ "${free:-$need}" -lt "$need" ] || return 0
    need=$(((need + 999999) / 1000000))
    fail "not enough disk space for agy: it needs $need MB, $((free / 1000000)) MB are free" 20
}

# As the account's user, with nothing of whoever asks and a home folder that goes afterwards.
as_user() {
    setpriv --reuid="$uid" --regid="$(id -g "$uid")" --init-groups \
        env -i HOME="$lab" PATH=/usr/bin:/bin LANG=C.UTF-8 \
        AGY_CLI_DISABLE_AUTO_UPDATE=true AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true "$@"
}

# Whether the release says who it is when asked the way the app asks. It needs neither a network
# nor a sign-in for that.
runs() {
    lab=$(mktemp -d "${TMPDIR:-/tmp}/cm-agy.XXXXXX") && chown "$uid" "$lab" ||
        fail "cannot try agy $version: there is no folder to try it in"
    hello='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientInfo":{"name":"claude-manager","title":"Claude Manager","version":"0"},"clientCapabilities":{}}}'
    answer=$(cd "$lab" && printf '%s\n' "$hello" |
        as_user timeout -k 5 90 "$opt/$version/agy" acp 2>"$opt/.said" | head -c 65536)
    said=$(tail -n 1 "$opt/.said" 2>/dev/null | cut -c 1-300)
    rm -rf "$lab" "$opt/.said"
    lab=
    case $answer in
    *"\"agentInfo\":{"*"\"version\":\"$version\""*) return 0 ;;
    esac
    return 1
}

# Whoever starts agy from now on gets this release; what runs goes on with the one it has.
settle() {
    if [ "$(readlink "$opt/current")" != "$version" ]; then
        runs || fail "agy $version does not run here: ${said:-it gave no answer}"
        ln -sfn "$version" "$opt/.current" && mv -T "$opt/.current" "$opt/current" ||
            fail "cannot make agy $version the current one"
    fi
    sync -f "$opt" || fail "cannot write agy $version to the disk"
    rm -rf "$opt/.download"
    echo "installed $version"
}

machine=$(uname -m)
case "$machine" in
arm64) machine=aarch64 ;;
amd64) machine=x86_64 ;;
esac
package=$(printf '%s\n' "$packages" |
    awk -v machine="$machine" '$1 == machine { print $2, $3, $4 }')
[ -n "$package" ] || fail "there is no agy package for $machine" 21
name=${package%% *}
sum=${package##* }
bytes=${package#* }
bytes=${bytes% *}

rm -rf "$unpack"
# A release is only ever put in place whole.
if [ -x "$opt/$version/agy" ]; then
    settle
    exit 0
fi

work=$opt/.download/$(printf %.12s "$sum")
for other in "$opt"/.download/*; do
    [ "$other" = "$work" ] || rm -rf "$other"
done
mkdir -p "$work" 2>/dev/null
need_room
[ -d "$work" ] || fail "cannot create $work"
rm -f "$work/stop" "$work/unpacked" "$work"/piece-*.pid "$work"/piece-*.said

