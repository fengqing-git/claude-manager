#!/usr/bin/env bash
# Replays the commits of a private branch onto the GitHub history as a new local branch by zoefix,
# leaving out the private paths, then runs the pre-push checks on it. Pushes nothing and touches no
# checkout. docs/release.md, 〈私有分支搬到 GitHub〉.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=transplant.sh

usage() {
    cat <<'EOF'
Usage: scripts/dev/transplant.sh <private base> <private head> <GitHub base> <new branch>

  Replays <private base>..<private head> (its first-parent line; a merge becomes one commit) onto
  <GitHub base> as the new local branch <new branch>. Each commit is a three-way merge of its own
  changes without the private paths; a conflict stops before the branch exists. The new commits
  are by zoefix and keep their messages and trailers. Prints the new branch's commit.
EOF
    exit "${1:-2}"
}

[[ ${1:-} == -h || ${1:-} == --help ]] && usage 0
[[ $# -eq 4 ]] || usage
command -v python3 >/dev/null 2>&1 || { printf '%s: python3 is missing\n' "$prog" >&2; exit 1; }
exec python3 -I -B "$root/scripts/dev/transplant.py" --repo "$root" "$@"
