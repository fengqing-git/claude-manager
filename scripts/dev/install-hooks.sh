#!/usr/bin/env bash
# Sets up a repository for developing on GitHub (docs/release.md, 〈推送前檢查〉): a pre-push
# hook in the git common dir, so every worktree has it, that runs `check-push` on every push except
# to the URLs listed as private; and the private paths of public-exclude.txt in info/exclude, so a
# checkout of a public branch never adds them by accident. Safe to run again; a pre-push hook it did
# not write is left as it is.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=install-hooks.sh
repo=$root
private=()

usage() {
    cat <<'EOF'
Usage: scripts/dev/install-hooks.sh [--repo <path>] [--private-remote <url>]...

  --repo <path>            the repository to set up (default: the one this script is in)
  --private-remote <url>   a push URL the check skips, such as the private repository's;
                           may be given more than once and is kept for later runs
EOF
    exit "${1:-2}"
}

while (($#)); do
    case $1 in
        --repo) [[ $# -ge 2 && -n $2 ]] || usage; repo=$2; shift 2 ;;
        --private-remote) [[ $# -ge 2 && -n $2 ]] || usage; private+=("$2"); shift 2 ;;
        -h | --help) usage 0 ;;
        *) usage ;;
    esac
done

die() { printf '%s: %s\n' "$prog" "$*" >&2; exit 1; }
note() { printf '%s\n' "$*" >&2; }

command -v python3 >/dev/null 2>&1 || die "python3 is missing"
common=$(git -C "$repo" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) \
    || die "$repo is not in a git repository"
if hooks_path=$(git -C "$repo" config --get core.hooksPath); then
    die "core.hooksPath is $hooks_path, so git does not run the hooks in $common/hooks; unset it first"
fi
source_dir="$root/scripts/release"
for file in export_public.py push_scan.py push_check.py public-exclude.txt; do
    [[ -f $source_dir/$file ]] || die "$source_dir/$file is missing"
done
mkdir -p "$common/hooks" "$common/info"

# Replaces the lines from a line starting with <begin> to one starting with <end> in <file> with
# $BLOCK, or appends $BLOCK when <file> has no such lines.
put_block() {
    local file=$1 begin=$2 end=$3 temporary
    temporary=$(mktemp "$file.XXXXXX")
    if [[ -f $file ]] && grep -q "^$begin" "$file"; then
        grep -q "^$end" "$file" || { rm -f "$temporary"; die "$file has '$begin' without '$end'; fix it by hand"; }
        awk -v begin="$begin" -v end="$end" '
            BEGIN { block = ENVIRON["BLOCK"] }
            index($0, begin) == 1 { print block; skipping = 1; next }
            skipping && index($0, end) == 1 { skipping = 0; next }
            !skipping { print }' "$file" >"$temporary"
    else
        {
            if [[ -s $file ]]; then
                cat "$file"
                [[ -z $(tail -c 1 "$file") ]] || printf '\n'
            fi
            printf '%s\n' "$BLOCK"
        } >"$temporary"
    fi
    chmod "$4" "$temporary"
    mv "$temporary" "$file"
}

# 1. The checker, copied into the hooks so that every worktree runs the same one, whatever it has
#    checked out. Run this script again after the checker changes.
staging=$(mktemp -d "$common/hooks/.cm-push-check.XXXXXX")
cp "$source_dir/export_public.py" "$source_dir/push_scan.py" "$source_dir/push_check.py" "$staging/"
chmod 755 "$staging"
chmod 644 "$staging"/*.py
rm -rf "$common/hooks/cm-push-check"
mv "$staging" "$common/hooks/cm-push-check"

# 2. The pre-push hook.
hook="$common/hooks/pre-push"
BLOCK=$(cat <<'EOF'
# >>> cm-push-check: written by scripts/dev/install-hooks.sh (docs/release.md); keep it first
cm_common=$(git rev-parse --path-format=absolute --git-common-dir) || exit 1
cm_repo=$(git rev-parse --show-toplevel 2>/dev/null) || cm_repo=$cm_common
command -v python3 >/dev/null 2>&1 || { echo "pre-push: python3 is missing; nothing is pushed" >&2; exit 1; }
python3 -I -B "$cm_common/hooks/cm-push-check/push_check.py" --repo "$cm_repo" "$1" "$2" || exit 1
# <<< cm-push-check
EOF
)
export BLOCK
status=0
if [[ ! -e $hook && ! -L $hook ]]; then
    BLOCK=$'#!/bin/sh\n'"$BLOCK" put_block "$hook" '# >>> cm-push-check' '# <<< cm-push-check' 755
    note "Installed the pre-push check in $hook"
elif [[ ! -L $hook ]] && grep -q '^# >>> cm-push-check' "$hook"; then
    put_block "$hook" '# >>> cm-push-check' '# <<< cm-push-check' 755
    note "Updated the pre-push check in $hook"
else
    note "$hook already exists and was not written by this script, so it is left as it is. Put these"
    note "lines at its top yourself (they read the push from stdin, so before anything else does):"
    note ""
    note "$BLOCK"
    note ""
    status=1
fi

# 3. The private paths, so `git add` in a checkout of a public branch skips them.
BLOCK=$(
    printf '# >>> cm private paths: copied from scripts/release/public-exclude.txt by scripts/dev/install-hooks.sh\n'
    sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' "$source_dir/public-exclude.txt" | grep -v -e '^#' -e '^$'
    printf '# <<< cm private paths\n'
)
put_block "$common/info/exclude" '# >>> cm private paths' '# <<< cm private paths' 644
count=$(($(printf '%s\n' "$BLOCK" | wc -l) - 2))
note "Listed $count private path patterns in $common/info/exclude"

# 4. The URLs the check skips.
remotes="$common/info/cm-private-remotes"
if [[ ! -f $remotes ]]; then
    printf '# Push URLs that check-push skips (scripts/dev/install-hooks.sh --private-remote).\n' >"$remotes"
fi
for url in ${private[@]+"${private[@]}"}; do
    grep -qxF -- "$url" "$remotes" || printf '%s\n' "$url" >>"$remotes"
done
while IFS= read -r name; do
    url=$(git -C "$repo" remote get-url --push "$name" 2>/dev/null) || continue
    if grep -qxF -- "$url" "$remotes"; then
        note "Pushes to $name are not checked (listed as private)"
    else
        note "Pushes to $name are checked; if it is the private repository, run again with --private-remote <its push URL>"
    fi
done < <(git -C "$repo" remote)

# 5. The deny list the check reads.
deny="${CM_PUBLIC_DENY:-$common/info/public-deny.txt}"
if [[ ! -f $deny ]]; then
    note "The deny list $deny is missing, so every checked push is refused until it is there (docs/release.md)"
fi
exit "$status"
