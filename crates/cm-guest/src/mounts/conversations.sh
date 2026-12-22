# Mounts the conversation view ($1, a share key) over the disk's own folder ($2). What is on the
# disk goes into the view first, as far as somebody is using it: a conversation must not go on in
# the view without its beginning. The rest, and what was written in between, follows beside the
# mounted view, under the lock Claude Manager waits for. $3 is the user, $4 their ~/.claude, $5
# the marker and $6 the report of the helper $7.
cm_view() {
    cm_wait "$1" || { fail=1; return; }
    install -d -m 0750 -o root -g "$(id -g "$3")" /run/cm-conversations || { fail=1; return; }
    (
        flock -w 10 8 || {
            echo "cm: conversations are still being moved into the view" >&2
            exit 1
        }
        # The view covers the disk's folder in ~/.claude, not in this second place of it.
        [ "$4" -ef /run/cm-conversations/disk ] || {
            umount -l /run/cm-conversations/disk 2>/dev/null
            install -d -m 0700 /run/cm-conversations/disk &&
                mount --bind "$4" /run/cm-conversations/disk
        } || exit 1
        mount --make-private /run/cm-conversations/disk || exit 1
        rm -f "$6"
        printed=$(timeout -k 2 30 runuser -u "$3" -- python3 "$7" --before \
            /run/cm-conversations/disk/projects "$share_root/$1" "$5" </dev/null)
        case $? in
            75 | 124 | 137)
                echo "cm: conversations in use are still being copied into the view" >&2
                exit 1
                ;;
        esac
        rmdir "$4/.cm-native-projects" 2>/dev/null
        mount --bind "$share_root/$1" "$2" || exit 1
        setsid -f runuser -u "$3" -- python3 "$7" /run/cm-conversations/disk/projects \
            "$share_root/$1" "$5" "$6" "$printed" </dev/null >/dev/null 2>&1
    ) 8>/run/cm-conversations/moving || fail=1
}
