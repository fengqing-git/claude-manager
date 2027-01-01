# How agy is signed in, as the account's user and without a look at any secret: the first line is
# `key` or `key <host>` with a key of the person's, and where it goes if that is not Google;
# `google` with a Google account; `nothing` otherwise.
# Told: root (empty but in tests).
kept=$root/var/lib/cm/agy/key
# Settings that cannot be read say nothing about it, and agy goes by none of them then.
if ! provider=$("$root/usr/local/libexec/cm/agy-settings" provider 2>/dev/null); then
    provider=
    [ ! -s "$kept" ] || provider=gemini
fi
if [ "$provider" = gemini ]; then
    if [ -s "$kept" ]; then
        echo "key $(sed -n 's/^host=//p' "$kept" | head -n 1)"
    else
        # agy wants a key then and has none: a Google account does not count until the setting goes,
        # which `forget` of `key.sh` sees to.
        echo nothing
    fi
    exit 0
fi
for token in "$HOME"/.gemini/antigravity-cli/antigravity-oauth-token*; do
    if [ -s "$token" ]; then
        echo google
        exit 0
    fi
done
echo nothing
