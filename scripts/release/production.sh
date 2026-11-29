# shellcheck shell=bash
# shellcheck disable=SC2034 # the sourcing scripts read these variables
# The account server the production apps sign in to, and the repository they look for updates
# in, exactly as the justfile's bundle-production recipe builds them. Sourced by release.sh and
# scripts/browser/windows-build/build_windows_test.sh (whose test builds take no updates).

# Sets production_url, production_keys and production_repo from <justfile>; returns 1 when the
# recipe no longer has exactly one such line.
production_server() {
    local line
    line="$(grep -E '^ +CM_BUILD_SERVER_URL=[^ ]+ CM_BUILD_SERVER_KEYS="[^"]+" CM_BUILD_UPDATE_REPO=[^ ]+ just bundle$' "$1" || true)"
    [[ $(grep -c . <<<"$line") == 1 ]] || return 1
    production_url="$(sed -E 's/^.*CM_BUILD_SERVER_URL=([^ ]+) .*$/\1/' <<<"$line")"
    production_keys="$(sed -E 's/^.*CM_BUILD_SERVER_KEYS="([^"]+)".*$/\1/' <<<"$line")"
    production_repo="$(sed -E 's/^.*CM_BUILD_UPDATE_REPO=([^ ]+) .*$/\1/' <<<"$line")"
}
