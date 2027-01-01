# Signs agy's Google account out, as the account's user: agy does it itself, and what it leaves
# of the sign-in goes as well: also the Google project of that account, which the next one must
# not work in. A key of the person's stays, whether agy goes by it or not.
# Told: root (empty but in tests), and launcher.
said=$("$root$launcher" --settings '{"modelProvider":""}' logout </dev/null 2>&1)
status=$?
rm -f -- "$HOME"/.gemini/antigravity-cli/antigravity-oauth-token* \
    "$HOME"/.gemini/antigravity-cli/cache/default_project_id.txt ||
    exit 1
# Without the program there is nothing else that is signed in.
[ "$status" = 0 ] || [ "$status" = 127 ] || {
    printf '%s\n' "$said" | tail -n 1 >&2
    exit "$status"
}
