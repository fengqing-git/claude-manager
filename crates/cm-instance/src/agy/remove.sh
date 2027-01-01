# Takes the account's agy out of Linux, as root. It may run any number of times: what a run that
# was cut off leaves behind, the next one takes.
# Told: root (empty but in tests), uid and home of the account's user, and deletes_records: `yes`
# deletes agy's conversations too, all but worktrees with files in them.
# The person's key and agy's sign-in go in any case, and what agy makes again. What the person wrote
# stays, and so does all else in ~/.gemini, which other programs of Google's use as well. What is
# neither known to be agy's nor known to be theirs is moved to ~/.gemini/removed-antigravity-cli,
# and the last line on standard output then is `set aside <that folder>`.
# Exit 0: it is gone, or was never there. 3: its conversations were to go, but their folder leads
# somewhere else, and nothing was touched. After any but 0 the reason is the last line on
# standard error; it names no file of the person's.
# The functions of codex/common.sh come before this.
set -eu
export LC_ALL=C
launcher=$root/usr/local/bin/agy
releases=$root/usr/local/lib/cm/agy

# fail WHY [STATUS]
fail() {
    printf '%s\n' "$1" >&2
    exit "${2:-1}"
}

# Of the processes given, those that run a program from the releases. Its name ends in
# " (deleted)" once the file is gone. In a container the same name is another program.
running() {
    for pid in "$@"; do
        process=$root/proc/$pid
        case "$(readlink "$process/exe" 2>/dev/null)" in
        "$programs"/*) ;;
        *) continue ;;
        esac
        [ ! -e "$process/root" ] || [ "$process/root" -ef "$root/" ] || continue
        echo "$pid"
    done
}

# Ends every program that still runs: asked first, forced after three seconds.
end_all() {
    left=$(running $(cd "$root/proc" 2>/dev/null && echo [0-9]*))
    for signal in TERM KILL; do
        [ -n "$left" ] || return 0
        kill -s "$signal" $left 2>/dev/null || true
        looks=0
        while left=$(running $left) && [ -n "$left" ] && [ "$looks" -lt 15 ]; do
            sleep 0.2
            looks=$((looks + 1))
        done
    done
}

# Settled before anything is touched. What is mounted there is not agy's.
programs=$(real "${releases%/*}")/agy
if [ ! -L "$releases" ] && [ -n "$(mounted_at "$programs")" ]; then
    fail "will not delete ${releases#"$root"}: another folder is mounted there"
fi
place=
case $home in /*) place=$(real "$home") ;; esac
case $place in
*[!/]*) ;;
*) fail "will not delete agy's files: the account's user has no home folder" ;;
esac
if [ -d "$place" ] && [ -z "$(find "$place" -prune -user "$uid" 2>/dev/null)" ]; then
    fail "will not delete agy's files: the home folder is not the account's user's"
fi
shared=$place/.gemini
records=$shared/antigravity-cli
if [ -L "$shared" ] || [ -L "$records" ] || [ -n "$(mounted_at "$records")" ] ||
    [ -n "$(mounted_at "$shared" | grep -xF -e "$shared")" ]; then
    # It may be the folder of another Linux, or of the computer, and with it the sign-in there.
    [ "$deletes_records" != yes ] ||
        fail "will not delete agy's conversations: their folder leads to another one" 3
    echo "agy's folder leads to another one, whose sign-in stays" >&2
    shared= records=
fi

end_all

# The program goes last, so that a run that is cut off leaves no command without its program.
# The person may have an `agy` of their own there.
is_foreign "$launcher" || rm -f -- "$launcher"
for name in agy agy-settings agy-plugin agy-mcp agy-guard agy-guard.py agy-shell; do
    rm -f -- "$root/usr/local/libexec/cm/$name"
done
rm -rf -- "$root/var/lib/cm/agy"

# Somebody may have started it again until just now.
end_all

# discard PATH: the first thing `rm` says, without the name of the file, is why it does not go.
discard() {
    why=$(rm -rf -- "$1" 2>&1 | sed -n '1s/.*: //p')
    [ -z "$why" ] || fail "cannot delete all of agy's files: $why"
}

# A folder that is not there yet, with a name that says what is in it.
new_folder() {
    aside=$shared/removed-antigravity-cli
    number=1
    while [ -e "$aside" ] || [ -L "$aside" ]; do
        number=$((number + 1))
        aside=$shared/removed-antigravity-cli-$number
    done
    mkdir "$aside" && chown "$uid" "$aside" || fail "cannot make a folder beside agy's"
}

# Our own plugin of agy, with what a power cut left of one, and what agy kept for it. The person may
# have one of that name, and what it kept for theirs is beside ours.
if [ -n "$shared" ]; then
    config=$shared/config
    plugin=$config/plugins/claude-manager
    if [ ! -L "$config" ] && [ ! -L "$config/plugins" ] && [ ! -L "$plugin" ]; then
        if [ -f "$plugin/claude-manager.json" ] || [ ! -e "$plugin" ]; then
            discard "$plugin"
            discard "$records/plugin_data/claude-manager"
            rmdir -- "$records/plugin_data" 2>/dev/null || true
        fi
        for entry in "$config"/.claude-manager-*; do
            [ ! -d "$entry" ] || discard "$entry"
        done
    fi
fi

# Whoever changes these names changes what `scripts/agy/names.py` reads here: every scene there
# looks whether agy writes one that is none of them.
aside=
for entry in ${records:+"$records"/* "$records"/.[!.]* "$records"/..?*}; do
    [ -e "$entry" ] || [ -L "$entry" ] || continue
    case ${entry##*/} in
    # The person's, by agy's own documents, and what their plugins keep.
    settings.json* | keybindings.json | skills | themes | statusline.sh | plugin_data) ;;
    # Conversations, and in `history.jsonl` every word that was typed in a terminal.
    conversations | conversations_precompact | conversation_summaries.db* | history.jsonl* | \
        brain | annotations | implicit | media_cas)
        [ "$deletes_records" != yes ] || discard "$entry"
        ;;
    worktrees)
        # What is not committed yet is nowhere else.
        [ "$deletes_records" != yes ] ||
            [ -n "$(find "$entry" ! -type d 2>/dev/null | head -n 1)" ] || discard "$entry"
        ;;
    antigravity-oauth-token* | installation_id | jetski_state.pbtxt | builtin | bin | cache | \
        cli.log | crashes | daemon | log | mcp | presence | updater | .settings.json.cm-??????)
        discard "$entry"
        ;;
    *)
        # It may be the person's, and it may be the sign-in of a later release: where it is then,
        # agy looks for neither.
        [ -n "$aside" ] || new_folder
        why=$(mv -- "$entry" "$aside/" 2>&1 | sed -n '1s/.*: //p')
        if [ -e "$entry" ] || [ -L "$entry" ]; then
            # With something in it already, it stays.
            rmdir -- "$aside" 2>/dev/null || true
            fail "cannot move all of what is beside agy's files${why:+: $why}"
        fi
        ;;
    esac
done
if [ -n "$records" ]; then
    rmdir -- "$records" 2>/dev/null || true
    rm -f -- "$shared"/antigravity-oauth-token*
fi

# A release with its `agy` is taken for a whole one (`install.sh`): that goes first. Of a link
# only the link goes.
[ -L "$releases" ] || rm -rf -- "$releases/current" "$releases"/*/agy
rm -rf -- "$releases"
rmdir "${releases%/*}" 2>/dev/null || true
[ -z "$aside" ] || echo "set aside ~/.gemini/${aside##*/}"
