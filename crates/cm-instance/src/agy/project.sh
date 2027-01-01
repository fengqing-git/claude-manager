# The Google project that agy keeps for whoever is signed in, as the account's user: a sum of what
# it keeps, which the app can tell from another without having its name; nothing without one. Where
# it is still as `was` says, it goes instead.
# Told: was (empty to look only).
project=$HOME/.gemini/antigravity-cli/cache/default_project_id.txt
[ -f "$project" ] || exit 0
sum=$(cksum <"$project") || exit 1
if [ "$sum" = "$was" ]; then
    rm -f -- "$project"
else
    printf '%s\n' "$sum"
fi
