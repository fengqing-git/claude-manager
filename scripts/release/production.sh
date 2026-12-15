# shellcheck shell=bash
# shellcheck disable=SC2034 # the sourcing scripts read these variables
# The account server the production apps sign in to, the key their plugin store signs packages
# with, and the repository they look for updates in, exactly as the justfile's bundle-production
# recipe builds them. Sourced by release.sh and
# scripts/browser/windows-build/build_windows_test.sh (whose test builds take no updates).

# Sets production_url, production_keys, production_store_keys and production_repo from <justfile>;
# returns 1 when the recipe no longer has exactly one such line, or its store key is wrong.
production_server() {
    local line
    line="$(grep -E '^ +CM_BUILD_SERVER_URL=[^ ]+ CM_BUILD_SERVER_KEYS="[^"]+" CM_BUILD_STORE_KEYS="[^"]+" CM_BUILD_UPDATE_REPO=[^ ]+ just bundle$' "$1" || true)"
    [[ $(grep -c . <<<"$line") == 1 ]] || return 1
    production_url="$(sed -E 's/^.*CM_BUILD_SERVER_URL=([^ ]+) .*$/\1/' <<<"$line")"
    production_keys="$(sed -E 's/^.*CM_BUILD_SERVER_KEYS="([^"]+)".*$/\1/' <<<"$line")"
    production_store_keys="$(sed -E 's/^.*CM_BUILD_STORE_KEYS="([^"]+)".*$/\1/' <<<"$line")"
    production_repo="$(sed -E 's/^.*CM_BUILD_UPDATE_REPO=([^ ]+) .*$/\1/' <<<"$line")"
    if ! is_store_key "$production_store_keys"; then
        printf 'CM_BUILD_STORE_KEYS must be one "<keyId> <key>" whose id is that of the key: %s\n' \
            "$production_store_keys" >&2
        return 1
    fi
}

# Whether <text> is exactly one `<keyId> <key>`: 32 bytes in base64url, after the first 16 hex
# digits of their SHA-256. With a wrong character, or two keys on the line, the app would trust
# no store key at all and install no plugin from the store.
is_store_key() {
    python3 -I - "$1" <<'PY'
import base64, hashlib, re, sys

match = re.fullmatch(r"([0-9a-f]{16}) ([A-Za-z0-9_-]{43})", sys.argv[1])
if not match:
    sys.exit(1)
raw = base64.urlsafe_b64decode(match[2] + "=")
exact = base64.urlsafe_b64encode(raw).decode() == match[2] + "="
sys.exit(0 if exact and hashlib.sha256(raw).hexdigest()[:16] == match[1] else 1)
PY
}
