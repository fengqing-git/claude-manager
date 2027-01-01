# Installs exactly Codex $version below $root/usr/local/lib/cm/codex, as root, and touches
# nothing else.
#
# Told: root (empty but in tests), version, earlier (the releases that will do as well: while
# `current` leads to one of them, this one only gets its place beside it, and `codex-renew`
# changes to it once nobody needs the other), downloads (the address the packages are at),
# protocols (all that curl may speak), unpacked (what a package takes at most once unpacked) and
# packages (a line for each: machine, kind, bytes, SHA-256).
# Says: "bytes <received> <all>" every second, "unpacking" and "installed <version>".
# Exit 20: the disk has no room. Exit 21: there is no package for this machine. Exit 22: something
# is mounted where it goes. After any other failure another attempt may do better; it goes on
# where this one stopped, to the byte.
set -u
umask 022
piece=4000000
spare=200000000
opt=$root/usr/local/lib/cm/codex
unpack=$opt/.unpack
work=
is_fetching=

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
    rm -rf "$unpack"
    exit "$status"
}

mounted=$(mounted_at "$(real "$opt")")
[ -z "$mounted" ] || fail "will not install Codex: something is mounted at $mounted" 22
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
    fail "not enough disk space for Codex: it needs $need MB, $((free / 1000000)) MB are free" 20
}

# Whether the release in use is one that will do as well.
has_another() {
    now=$(readlink "$opt/current") && [ -x "$opt/current/bin/codex" ] || return 1
    case " $earlier " in *" $now "*) return 0 ;; esac
    return 1
}
settle() {
    has_another || { ln -sfn "$version" "$opt/.current" && mv -T "$opt/.current" "$opt/current"; } ||
        fail "cannot make Codex $version the current one"
    sync -f "$opt" || fail "cannot write Codex $version to the disk"
    rm -rf "$opt/.download"
    echo "installed $version"
}

machine=$(uname -m)
case "$machine" in
arm64) machine=aarch64 ;;
amd64) machine=x86_64 ;;
esac
if command -v zstd >/dev/null 2>&1; then
    kind=tar.zst
    unpacker=zstd
else
    kind=tar.gz
    unpacker=gzip
fi
package=$(printf '%s\n' "$packages" |
    awk -v machine="$machine" -v kind="$kind" '$1 == machine && $2 == kind { print $3, $4 }')
[ -n "$package" ] || fail "there is no Codex package for $machine" 21
bytes=${package% *}
sum=${package#* }
name=codex-package-$machine-unknown-linux-musl.$kind

rm -rf "$unpack"
# A release is only ever put in place whole.
if [ -x "$opt/$version/bin/codex" ]; then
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

