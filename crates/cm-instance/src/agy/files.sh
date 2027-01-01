# For agy, after the functions that put Codex's files in place (`common.sh`, `files.sh` there):
# then come `put` and `offer` for our files and `finish_agy`, all of them in braces, so that a
# script that arrives cut short does nothing.
# Told: root (empty but in tests), version (the release the app goes with).
# Its last line is `installed <version>`, the release that starts, or `missing`.
releases=$root/usr/local/lib/cm/agy

# offer PATH MODE CONTENT: `put`, unless somebody else has something there.
offer() {
    if is_foreign "$root$1"; then
        echo "$1 is somebody else's and stays as it is" >&2
    else
        put "$@"
    fi
}

# Earlier releases go once the one of the app is in use and nothing runs from them any more.
tidy() {
    [ "$(readlink "$releases/current")" = "$version" ] || return 0
    [ -z "$(mounted_at "$(real "$releases")")" ] || return 0
    running=$(ls -l "$root"/proc/[0-9]*/exe 2>/dev/null)
    for release in "$releases"/*/; do
        release=${release%/}
        case ${release##*/} in "$version" | current) continue ;; esac
        [ ! -L "$release" ] || continue
        case $running in *" -> $(real "$release")/"*) continue ;; esac
        rm -rf -- "$release"
    done
}

finish_agy() {
    tidy
    release=$(readlink "$releases/current") || release=
    if [ -n "$release" ] && [ -x "$releases/$release/agy" ]; then
        echo "installed $release"
    else
        echo missing
    fi
}
