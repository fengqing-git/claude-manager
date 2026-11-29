#!/usr/bin/env bash
# Publishes this private repository's client as the public repository zoefix/claude-manager: each
# export is one new commit by zoefix with no trailers, holding `git archive` of a private revision
# without the paths in public-exclude.txt, after the leak checks pass. `push` sends it to GitHub,
# as zoefix only. The steps and checks: docs/release.md.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=export-public.sh

usage() {
    cat <<'EOF'
Usage: scripts/release/export-public.sh <command> [options]

  check [--rev <rev>]                    build the public tree of <rev> (default HEAD) and run the
                                         leak checks; changes nothing
  export [--rev <rev>] [--message <m>]   commit the public tree of <rev> to the public repository
                                         as zoefix ("Claude Manager <version>" unless --message);
                                         prints the new commit
  push                                   push the public main to GitHub as zoefix (needs the
                                         owner's consent); prints the pushed commit for
                                         release.sh --commit

The public repository is $CM_PUBLIC_REPO, by default
/Volumes/Data/Developer/rust/claude-manager-public; export creates it on the first run.
EOF
    exit "${1:-2}"
}

[[ $# -ge 1 ]] || usage
command=$1
shift
case $command in
    -h | --help) usage 0 ;;
    check) set -- check --private "$root" "$@" ;;
    export | push)
        public="${CM_PUBLIC_REPO:-/Volumes/Data/Developer/rust/claude-manager-public}"
        set -- "$command" --private "$root" --public "$public" "$@"
        ;;
    *) usage ;;
esac
command -v python3 >/dev/null 2>&1 || { printf '%s: python3 is missing\n' "$prog" >&2; exit 1; }
CM_RELEASE_PROG=$prog exec python3 -I "$root/scripts/release/export_public.py" "$@"
