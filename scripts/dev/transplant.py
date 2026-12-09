"""Replays a branch of the private history onto the GitHub history, for transplant.sh.

The two histories share no commits, so each commit is applied as a three-way merge of its own
changes (its first parent as the base) onto the new branch, with the private paths of
public-exclude.txt left out of all three trees. The new commits are by zoefix as author and
committer, keep their messages and trailers as they are, and record times in UTC. A conflict stops
everything before the branch exists. Works on objects and refs only: no checkout, index or HEAD is
touched, so it also runs in a bare repository. docs/release.md describes when to use it.
"""

import argparse
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import export_public as ex  # noqa: E402
import push_check  # noqa: E402

SHA = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")
AUTHOR_TIME = re.compile(rb"^author .* <[^>]*> (\d+) [+-]\d{4}$", re.MULTILINE)
MAX_SHOWN = 40


def resolve(git, rev, what):
    sha = git.text("rev-parse", "--verify", "--quiet", "--end-of-options", f"{rev}^{{commit}}", check=False)
    if not SHA.fullmatch(sha):
        ex.fail(f"the {what} {rev!r} is not a commit")
    return sha


class Trees:
    """Trees without the private paths, rebuilt only along the paths that change."""

    def __init__(self, git, excludes):
        self.git, self.excludes = git, excludes
        self.empty = git.text("hash-object", "-t", "tree", "/dev/null")
        self.public, self.pruned = {}, {}

    def of(self, commit):
        if commit not in self.public:
            listed = self.git.run("ls-tree", "-r", "-z", "--name-only", "--full-tree", commit).stdout
            roots = {self.excludes.root(path) for path in listed.decode("utf-8", "surrogateescape").split("\0") if path}
            self.public[commit] = self.without(self.git.text("rev-parse", f"{commit}^{{tree}}"), frozenset(roots - {None}))
        return self.public[commit]

    def without(self, tree, paths):
        if not paths:
            return tree
        key = (tree, paths)
        if key not in self.pruned:
            here = {path for path in paths if "/" not in path}
            below = {}
            for path in paths - here:
                folder, _, rest = path.partition("/")
                below.setdefault(folder, set()).add(rest)
            entries = []
            for entry in self.git.run("ls-tree", "-z", tree).stdout.split(b"\0"):
                if not entry:
                    continue
                meta, _, name = entry.partition(b"\t")
                mode, kind, sha = meta.decode("ascii").split(" ")
                text = name.decode("utf-8", "surrogateescape")
                if text in here:
                    continue
                if kind == "tree" and text in below:
                    sha = self.without(sha, frozenset(below[text]))
                    if sha == self.empty:
                        continue
                entries.append(f"{mode} {kind} {sha}\t".encode("ascii") + name)
            data = b"".join(entry + b"\0" for entry in entries)
            self.pruned[key] = self.git.text("mktree", "-z", data=data)
        return self.pruned[key]


def first_parent_chain(git, base, head):
    commits = git.text("rev-list", "--reverse", "--first-parent", head, f"^{base}").split()
    if not commits:
        ex.fail("the private branch has no commits after its base")
    oldest = git.text("rev-parse", f"{commits[0]}^1", check=False)
    if oldest != base:
        ex.fail(f"the private base {base[:12]} is not on the first-parent line of {head[:12]}")
    return commits


def message_of(git, sha):
    data = git.run("cat-file", "commit", sha).stdout
    head, _, body = data.partition(b"\n\n")
    match = AUTHOR_TIME.search(head)
    if not match:
        ex.fail(f"{sha[:12]} has no readable author line")
    return body, match.group(1).decode("ascii")


class Conflict(Exception):
    def __init__(self, files, messages):
        super().__init__("conflict")
        self.files, self.messages = files, messages


def replay(git, trees, commit, onto):
    """The new commit for <commit> on top of <onto>, or None when its changes are already there."""
    parent = git.text("rev-parse", f"{commit}^1")
    onto_tree = git.text("rev-parse", f"{onto}^{{tree}}")
    merged = git.run("merge-tree", "--write-tree", "--name-only", f"--merge-base={trees.of(parent)}",
                     onto_tree, trees.of(commit), check=False)
    output = merged.stdout.decode("utf-8", "replace")
    if merged.returncode == 1:
        sections = output.split("\n\n", 1)
        files = sorted({line for line in sections[0].splitlines()[1:] if line})
        messages = [line for line in (sections[1] if len(sections) > 1 else "").splitlines()
                    if line.startswith("CONFLICT")]
        raise Conflict(files, messages)
    if merged.returncode != 0:
        ex.fail(f"git merge-tree failed on {commit[:12]}: {merged.stderr.decode('utf-8', 'replace').strip()}")
    tree = output.split("\n", 1)[0].strip()
    if tree == onto_tree:
        return None
    message, author_time = message_of(git, commit)
    now = f"{int(time.time())} +0000"
    people = {"GIT_AUTHOR_NAME": ex.IDENTITY_NAME, "GIT_AUTHOR_EMAIL": ex.IDENTITY_EMAIL,
              "GIT_AUTHOR_DATE": f"{author_time} +0000", "GIT_COMMITTER_NAME": ex.IDENTITY_NAME,
              "GIT_COMMITTER_EMAIL": ex.IDENTITY_EMAIL, "GIT_COMMITTER_DATE": now}
    return git.text("commit-tree", "--no-gpg-sign", tree, "-p", onto, "-F", "-", data=message, extra_env=people)


def stop_at(commit, subject, conflict, onto, made):
    ex.say(f"Conflict replaying {commit[:12]} ({subject}) in {len(conflict.files)} file(s):")
    for path in conflict.files[:MAX_SHOWN]:
        ex.say(f"  {path}")
    if len(conflict.files) > MAX_SHOWN:
        ex.say(f"  … and {len(conflict.files) - MAX_SHOWN} more")
    for line in conflict.messages[:MAX_SHOWN]:
        ex.say(f"  {line}")
    before = (f"the {made} commit(s) before it are replayed in {onto[:12]}, so a branch made there can take "
              "this one by hand" if made else "nothing before it was replayed")
    ex.fail(f"stopped at {commit[:12]}; no branch was made, and {before}. A GitHub base closer to the private "
            "base (after the bridge commit) conflicts less")


def transplant(repo, private_base, private_head, github_base, branch):
    git = ex.Git(repo)
    if git.run("check-ref-format", "--branch", branch, check=False).returncode != 0 or branch.startswith("-"):
        ex.fail(f"{branch!r} is not a valid branch name")
    if git.run("rev-parse", "--verify", "--quiet", f"refs/heads/{branch}", check=False).returncode == 0:
        ex.fail(f"the branch {branch} already exists")
    base = resolve(git, private_base, "private base")
    head = resolve(git, private_head, "private head")
    onto = resolve(git, github_base, "GitHub base")
    lists = [git.run("show", f"{rev}:{ex.EXCLUDE_FILE}", check=False) for rev in (onto, head)]
    if any(result.returncode != 0 for result in lists):
        ex.fail(f"both the GitHub base and the private head must have {ex.EXCLUDE_FILE}")
    trees = Trees(git, ex.Excludes("\n".join(result.stdout.decode("utf-8") for result in lists)))
    made = 0
    for commit in first_parent_chain(git, base, head):
        subject = git.text("log", "-1", "--format=%s", commit)
        try:
            new = replay(git, trees, commit, onto)
        except Conflict as conflict:
            stop_at(commit, subject, conflict, onto, made)
        if new is None:
            ex.say(f"  {commit[:12]} skipped, its changes are already there: {subject}")
            continue
        ex.say(f"  {commit[:12]} -> {new[:12]} {subject}")
        onto, made = new, made + 1
    if not made:
        ex.fail("every commit's changes are already in the GitHub base; no branch was made")
    git.run("update-ref", "-m", "transplant", f"refs/heads/{branch}", onto, "0" * len(onto))
    ex.say(f"Made {branch} at {onto} ({made} commits by {ex.IDENTITY_NAME})")
    push_check.run_checks(repo, [onto], [resolve(git, github_base, "GitHub base")],
                          f"of {branch}; it stays for you to fix, but the pre-push check will refuse it")
    ex.say(f"{branch} passes the pre-push checks")
    print(onto)


def main(arguments):
    parser = argparse.ArgumentParser(prog="transplant.sh")
    parser.add_argument("--repo", required=True)
    for name in ("private_base", "private_head", "github_base", "branch"):
        parser.add_argument(name)
    options = parser.parse_args(arguments)
    try:
        transplant(options.repo, options.private_base, options.private_head, options.github_base, options.branch)
    except ex.Failure as error:
        print(f"transplant.sh: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
