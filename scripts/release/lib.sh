# shellcheck shell=bash
# shellcheck disable=SC2034,SC2154 # the sourcing scripts set and read these variables
# Shared by release.sh and scripts/release/linux-image.sh: messages, the release key, signed
# documents and the GitHub steps. Callers set root, prog, openssl, release_key, trusted_keys,
# dry_run, assume_yes and tmp. docs/release.md describes the documents and the steps.

github_repo="zoefix/claude-manager"
# The GitHub accounts that may write releases, one login each (docs/release.md 〈金鑰與身分〉
# says how to add or remove one). gh's signed-in account is checked against it before every
# write; nothing here switches gh accounts, signs in or signs out.
github_identities=(zoefix fengqing-git)
github_releases="https://github.com/$github_repo/releases"
# GitHub's limit for one release file.
asset_limit=$((2 * 1024 * 1024 * 1024))
download_base=$github_releases
curl_proto="=https"
asset_paths=()

say() { printf '%s\n' "$*" >&2; }
die() {
    say "$prog: $*"
    exit 1
}
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is missing${2:+ ($2)}"; }
py() { CM_RELEASE_PROG=$prog python3 -I "$root/scripts/release/helper.py" "$@"; }

# What stops a real run; a dry run reports it and goes on.
stop() {
    if ((dry_run)); then
        say "dry run: a real run stops here: $*"
    else
        die "$*"
    fi
}

# ---- the release key and signed documents ----

# The release keys the app trusts: CM_BUILD_RELEASE_KEYS when set (a test build trusts only
# those), otherwise the daemon's built-in RELEASE_KEYS.
trusted_release_keys() {
    if [[ -n ${CM_BUILD_RELEASE_KEYS+set} ]]; then
        say "note: trusting the release keys in CM_BUILD_RELEASE_KEYS, not the built-in ones"
        printf '%s\n' "$CM_BUILD_RELEASE_KEYS"
        return
    fi
    sed -n -E 's/^const RELEASE_KEYS: &str = "([^"]+)";$/\1/p' "$root/crates/cm-daemon/src/releases/mod.rs" | grep . ||
        die "could not find the release keys in crates/cm-daemon/src/releases/mod.rs"
}

# Checks the release key before anything else: OpenSSL 3, a private file outside the
# repository, and one of the keys the app trusts. Sets signing_id and signing_public.
open_release_key() {
    local signer
    if [[ ! -x $openssl ]] || ! "$openssl" version | grep -q '^OpenSSL 3'; then
        die "OpenSSL 3 is needed at $openssl (brew install openssl@3)"
    fi
    py private-file "$release_key" "the release signing key" "$root"
    "$openssl" pkey -in "$release_key" -pubout -outform DER >"$tmp/signer.der" 2>/dev/null ||
        die "could not read the release signing key"
    signer="$(py signer "$tmp/signer.der" "$trusted_keys")"
    read -r signing_id signing_public <<<"$signer"
}

# Signs <payload> into the envelope <out>: Ed25519 over exactly the payload's bytes.
sign_document() {
    "$openssl" pkeyutl -sign -rawin -inkey "$release_key" -in "$1" -out "$1.sig"
    py envelope "$1" "$1.sig" "$signing_id" "$2"
}

# Verifies the envelope <document> as the app does, leaves its payload in <dir>/payload.json and
# prints the signer's key id.
open_document() {
    local id
    id="$(py unpack "$1" "$2/payload.json" "$2/signature")"
    py public-der "$trusted_keys" "$id" "$2/key.der"
    "$openssl" pkeyutl -verify -rawin -pubin -keyform DER -inkey "$2/key.der" \
        -in "$2/payload.json" -sigfile "$2/signature" >/dev/null ||
        die "the signature of $1 does not verify"
    printf '%s\n' "$id"
}

# ---- GitHub ----

github() { env -u GH_REPO GH_HOST=github.com GH_PROMPT_DISABLED=1 GH_NO_UPDATE_NOTIFIER=1 gh "$@"; }

# Prints <jq> of an API read; nothing when the read fails (gh then prints the error body instead).
github_value() {
    local value
    value="$(github api "$1" --jq "$2" 2>/dev/null)" || return 0
    printf '%s\n' "$value"
}

# Whether <login> is one of github_identities, exactly.
github_writer() {
    local allowed
    for allowed in "${github_identities[@]}"; do
        [[ $1 == "$allowed" ]] && return 0
    done
    return 1
}

check_identity() {
    local login
    login="$(github_value user .login)"
    if [[ -z $login ]] || ! github_writer "$login"; then
        stop "gh is signed in as ${login:-no one}, which may not write releases (${github_identities[*]} may); make one of them gh's active account yourself, then run again"
    fi
}

# Every GitHub write goes through here: the identity is asked first, and a dry run only prints.
github_write() {
    if ((dry_run)); then
        local quoted
        quoted="$(printf ' %q' "$@")"
        say "  would run: gh$quoted"
        return
    fi
    check_identity
    github "$@"
}

# An API read: prints the HTTP status and leaves the body in <out>.
github_read() {
    local response status
    response="$(mktemp "$tmp/response.XXXXXX")"
    github api -i "$1" >"$response" 2>/dev/null || true
    status="$(head -n 1 "$response" | awk '{ print $2 }')"
    awk 'body { print } !body && /^\r?$/ { body = 1 }' "$response" >"$2"
    printf '%s\n' "${status:-000}"
}

# The commit to tag must be on the public repository's default branch, not only reachable
# through a fork.
check_commit() {
    local status branch compare
    status="$(github_read "repos/$github_repo/commits/$1" "$tmp/commit.json")"
    if [[ $status != 200 ]]; then
        stop "commit $1 is not in $github_repo on GitHub (HTTP $status)"
        return
    fi
    branch="$(github_value "repos/$github_repo" .default_branch)"
    compare="$(github_value "repos/$github_repo/compare/$branch...$1" .status)"
    case $compare in
        identical | behind) ;;
        *) stop "commit $1 is not on $github_repo's ${branch:-default} branch (${compare:-no answer})" ;;
    esac
}

check_new_tag() {
    local status
    status="$(github_read "repos/$github_repo/git/ref/tags/$1" "$tmp/tag.json")"
    case $status in
        404 | 409) ;; # 409: the repository has no commits yet
        200) stop "the tag $1 already exists in $github_repo" ;;
        *) stop "could not ask GitHub about the tag $1 (HTTP $status)" ;;
    esac
}

# Prints none, or draft when an earlier run left a draft of <tag> at <commit> (- for any).
release_state() {
    local state
    if ! github api "repos/$github_repo/releases?per_page=100" --paginate \
        --jq ".[] | select(.tag_name == \"$1\") | {draft, target_commitish, html_url}" >"$tmp/releases.json" 2>/dev/null; then
        stop "could not list the releases of $github_repo"
        echo none
        return
    fi
    if ! state="$(py release-state "$tmp/releases.json" "$2")"; then
        stop "$1 cannot be released"
        state=none
    fi
    echo "$state"
}

# Adds <path> to the release's files once it fits GitHub's limit; check_assets compares
# GitHub's record with the list this keeps.
add_asset() {
    local facts size
    facts="$(py file-facts "$1")"
    read -r size _ <<<"$facts"
    ((size <= asset_limit)) || die "$(basename "$1") is $size bytes; GitHub takes at most $asset_limit per file"
    printf '%s %s\n' "$(basename "$1")" "$facts" >>"$tmp/expected"
    asset_paths+=("$1")
}

# Creates the draft, or reuses the one an earlier run left (<state> from release_state), uploads
# every file and checks what GitHub stored.
# <state> <tag> <title> <text file> <commit, or - for the default branch> [more create flags]
stage_draft() {
    local state=$1 tag=$2 title=$3 text=$4 commit=$5 target=()
    shift 5
    [[ $commit == - ]] || target=(--target "$commit")
    if [[ $state == draft ]]; then
        say "Reusing the draft of $tag that an earlier run left"
        github_write release edit "$tag" --repo "$github_repo" --title "$title" --notes-file "$text"
        github_write release upload "$tag" --repo "$github_repo" --clobber "${asset_paths[@]}"
    else
        github_write release create "$tag" --repo "$github_repo" ${target[@]+"${target[@]}"} \
            --draft "$@" --title "$title" --notes-file "$text"
        github_write release upload "$tag" --repo "$github_repo" "${asset_paths[@]}"
    fi
    if ((dry_run)); then
        say "  would check the draft's files on GitHub: names, sizes and SHA-256 digests"
    else
        check_assets "$tag" draft "$commit"
    fi
}

# GitHub's record of <tag>'s files must match the list exactly. <tag> <draft|published> <commit or ->
check_assets() {
    github release view "$1" --repo "$github_repo" --json assets,isDraft,targetCommitish >"$tmp/view.json" ||
        die "could not read the release $1 from GitHub"
    py check-release "$tmp/view.json" "$tmp/expected" "$2" "$3"
}

check_tag() {
    local sha
    sha="$(github_value "repos/$github_repo/git/ref/tags/$1" 'select(.object.type == "commit") | .object.sha')"
    [[ -n $sha ]] || die "GitHub has no tag $1 on a commit"
    [[ $2 == - || $sha == "$2" ]] || die "the tag $1 points at $sha, not $2"
}

latest_tag() { github_value "repos/$github_repo/releases/latest" .tag_name; }

# Asks for <word> to be typed, unless --yes was given; a dry run never asks.
confirm() {
    ((assume_yes || dry_run)) && return 0
    local answer
    printf '%s Type %s to confirm: ' "$1" "$2" >&2
    read -r answer
    [[ $answer == "$2" ]]
}

# ---- public downloads ----

# A dry run may read the public files from a stand-in for GitHub's download URLs (tests).
use_download_base() {
    [[ -n ${CM_RELEASE_DOWNLOAD_BASE:-} ]] || return 0
    ((dry_run)) || die "CM_RELEASE_DOWNLOAD_BASE only applies to --dry-run"
    download_base=${CM_RELEASE_DOWNLOAD_BASE%/}
    curl_proto="=http,https"
}

# Downloads <url> to <out>; prints the HTTP status (000 when nothing answered).
fetch() {
    curl -sS -L --proto "$curl_proto" --proto-redir "$curl_proto" --max-time 300 \
        -o "$2" -w '%{http_code}' -- "$1" 2>/dev/null || true
}

# A newly published file may take a moment to be served.
fetch_published() {
    local attempt
    for attempt in 1 2 3 4 5 6 7 8 9 10 11 12; do
        [[ $(fetch "$1" "$2") == 200 ]] && return 0
        ((attempt == 12)) || sleep 5
    done
    return 1
}

# The size <url> serves, from a one-byte range request (or the whole length without ranges).
served_size() {
    : >"$tmp/served-headers"
    curl -sS -L --proto "$curl_proto" --proto-redir "$curl_proto" --max-time 120 -r 0-0 \
        -D "$tmp/served-headers" -o /dev/null -- "$1" 2>/dev/null || true
    tr -d '\r' <"$tmp/served-headers" | awk '
        /^HTTP\// { range = ""; len = "" }
        tolower($1) == "content-range:" { count = split($3, part, "/"); range = part[count] }
        tolower($1) == "content-length:" { len = $2 }
        END { print (range != "" ? range : len) }'
}
