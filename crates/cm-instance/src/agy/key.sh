# The person's API key for agy, and the address it is for: one file, which only they can read.
# As root. The key comes on standard input alone, so that it is in no list of processes and in no
# log. Told: root (empty but in tests), uid and home of the account's user, and what to do:
#   keep     what is on standard input takes the place of what was kept, and agy goes by it; when
#            either does not work out, all is as it was: at once, or where this is cut off without
#            a word, the next time a key is kept
#   forget   nothing is kept any more, whatever becomes of the settings, and agy goes by no key
# Ends with 78 when agy cannot read the person's settings, as `agy-settings` does.
# Of what is in the file, only the line `host=` is ever told to anybody (`sign_in.sh`).
set -eu
umask 077
folder=$root/var/lib/cm/agy
kept=$folder/key
# There from before a new key takes its place until agy goes by it: what was kept until then, and
# empty where nothing was.
before=$folder/.key.before
unfinished=
trap 'undo; [ -z "$unfinished" ] || rm -f -- "$unfinished"' EXIT
trap 'exit 1' HUP INT TERM

undo() {
    [ -f "$before" ] || return 0
    if [ -s "$before" ]; then
        # Both can be the same file still, which `mv` may leave alone.
        mv -f -- "$before" "$kept"
        rm -f -- "$before"
    else
        rm -f -- "$kept" "$before"
    fi
}

# settings WORD [CHANGES]: the person's settings, as them.
settings() {
    printf '%s' "${2:-}" |
        setpriv --reuid="$uid" --regid="$(id -g "$uid")" --init-groups \
            env -i HOME="$home" PATH=/usr/bin:/bin LANG=C.UTF-8 \
            "$root/usr/local/libexec/cm/agy-settings" "$1" >/dev/null 3<&-
}

keep() {
    # Nothing is touched while agy could not go by it.
    settings provider
    (umask 022 && mkdir -p "$folder")
    # What a power cut left of an earlier one goes first.
    undo
    rm -f -- "$folder"/.key.cm-??????
    unfinished=$(mktemp "$folder/.key.cm-XXXXXX")
    cat <&3 >"$unfinished"
    if [ "$(tail -n 1 "$unfinished")" != end ]; then
        echo "the key did not arrive whole" >&2
        exit 1
    fi
    chown "$uid" "$unfinished"
    chmod 0600 "$unfinished"
    # A power cut must not leave an empty file behind that name.
    sync -f "$unfinished"
    [ ! -d "$kept" ] || [ -L "$kept" ] || rm -rf -- "$kept"
    if [ -f "$kept" ]; then ln -f -- "$kept" "$before"; else : >"$before"; fi
    mv -f -- "$unfinished" "$kept"
    unfinished=
    settings change '{"modelProvider": "gemini"}'
    rm -f -- "$before"
}

# The key is for `keep` alone: no other program here has it as its input.
exec 3<&0 </dev/null
case $what in
keep) keep ;;
forget)
    rm -f -- "$folder"/.key.*
    rm -rf -- "$kept"
    settings change '{"modelProvider": null}'
    ;;
esac
