"""Decides whether a push may publish what it sends, for the pre-push hook of
scripts/dev/install-hooks.sh and `export-public.sh check-push`.

Every push is checked except one to a URL listed in <git common dir>/info/cm-private-remotes.
Only the commits no ref of the remote has yet are checked, each by its own changes (push_scan.py).
The deny list is read from outside version control, and without it nothing is pushed. Exit status
0 lets the push go on. docs/release.md describes the rules.

Usage: python3 -I push_check.py --repo <checkout or git dir> <remote> <url>   (pre-push input on stdin)
"""

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import export_public as ex  # noqa: E402
import push_scan as scan  # noqa: E402

PRIVATE_REMOTES = "cm-private-remotes"
MAX_SHOWN = 60
LIST_TIMEOUT = 60
GITHUB_SSH = re.compile(r"(?:ssh://)?git@github\.com[:/](.+?)(?:\.git)?/?")
SHA = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")


def parse_updates(text):
    """The pre-push input: [(local ref, local sha, remote ref, remote sha)]."""
    updates = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        fields = line.split(" ")
        if len(fields) != 4 or not SHA.fullmatch(fields[1]) or not SHA.fullmatch(fields[3]):
            ex.fail(f"line {number} of the input is not <local ref> <sha> <remote ref> <sha>")
        updates.append(tuple(fields))
    return updates


def private_remotes(common):
    path = Path(common, "info", PRIVATE_REMOTES)
    if not path.is_file():
        return set()
    lines = path.read_text(encoding="utf-8").splitlines()
    return {line.strip() for line in lines if line.strip() and not line.lstrip().startswith("#")}


def listing(url):
    """Where to list the remote's refs without credentials, and whether that is a local path."""
    match = GITHUB_SSH.fullmatch(url)
    if match:
        return f"https://github.com/{match.group(1)}.git", False
    if url.startswith("https://"):
        return url, False
    if os.path.isabs(url) or url.startswith("file:///"):
        return url, True
    return None, False


def present(git, shas):
    """The commits and tags among <shas> that this repository has."""
    if not shas:
        return []
    listed = git.run("cat-file", "--batch-check", data="".join(f"{sha}\n" for sha in sorted(shas)).encode())
    rows = (line.split() for line in listed.stdout.decode("ascii", "replace").splitlines())
    return [row[0] for row in rows if len(row) == 3 and row[1] in ("commit", "tag")]


def remote_known(git, remote, url, updates):
    """What the remote already has: every ref it lists (pull request heads included on GitHub),
    its remote-tracking refs here and the old values of the refs being pushed."""
    shas = {update[3] for update in updates if not scan.is_zero(update[3])}
    if re.fullmatch(r"[A-Za-z0-9._-]+", remote) and git.run("config", "--get", f"remote.{remote}.url",
                                                              check=False).returncode == 0:
        shas.update(git.text("for-each-ref", "--format=%(objectname)", f"refs/remotes/{remote}/").split())
    target, local = listing(url)
    listed = None
    if target and not target.startswith("-"):
        lister = ex.Git(git.folder, local_remote=local)
        try:
            listed = subprocess.run(["git", *lister.options, "-C", git.folder, "ls-remote", target],
                                    capture_output=True, env=ex.git_env(), timeout=LIST_TIMEOUT)
        except subprocess.TimeoutExpired:
            listed = None
    if listed is not None and listed.returncode == 0:
        shas.update(line.split("\t")[0] for line in listed.stdout.decode("ascii", "replace").splitlines()
                    if "\t" in line)
    else:
        ex.say(f"note: could not list the refs of {remote}; only its remote-tracking refs here count as published")
    return present(git, shas)


class Checker:
    """Collects the new commits of each pushed ref, then checks them oldest first."""

    def __init__(self, git, rules, foreign):
        self.git, self.rules, self.foreign = git, rules, foreign
        self.objects = scan.Objects(git)
        self.empty_tree = git.text("hash-object", "-t", "tree", os.devnull)
        self.commits, self.tips, self.found = [], [], {}

    def add(self, sha, texts):
        self.found.setdefault(sha, []).extend(texts)

    def findings(self):
        """Every finding as a printable line, in the order the commits were read."""
        return [f"  {sha[:12]} {text}" for sha, texts in self.found.items() for text in texts]

    def count(self):
        return sum(map(len, self.found.values()))

    def collect(self, sha, known):
        """Checks who made the new commits under <sha> and what their messages say."""
        kind, data = self.objects.read(sha)
        if kind == "tag":
            tag = scan.Commit(sha, data)
            self.add(sha, scan.people_findings(tag, self.foreign) + scan.message_findings(tag, self.rules, self.foreign))
            peeled = self.git.text("rev-parse", "--verify", "--quiet", f"{sha}^{{commit}}", check=False)
            if not SHA.fullmatch(peeled):
                self.add(sha, ["tag: it does not point at a commit"])
                return
            sha, kind = peeled, "commit"
        if kind != "commit":
            self.add(sha, [f"{kind or 'missing object'}: only commits and tags can be pushed"])
            return
        negatives = "".join(f"^{known_sha}\n" for known_sha in [*known, *self.tips])
        new = self.git.text("rev-list", "--topo-order", "--reverse", "--stdin",
                            data=f"{sha}\n{negatives}".encode()).split()
        self.tips.append(sha)
        if not new:
            return
        context = scan.Context(self.git, sha)
        for commit_sha in new:
            commit = scan.Commit(commit_sha, self.objects.read(commit_sha)[1])
            self.found.setdefault(commit_sha, [])
            self.add(commit_sha, scan.people_findings(commit, self.foreign)
                     + scan.message_findings(commit, self.rules, self.foreign))
            self.commits.append((commit, context))

    def check_changes(self):
        """Private paths and leaks in each commit's changes; False when it stopped early."""
        for commit, context in self.commits:
            if self.count() >= MAX_SHOWN:
                return False
            self.add(commit.sha, scan.change_findings(self.git, self.objects, commit, context, self.rules,
                                                      self.empty_tree))
        return True

    def close(self):
        self.objects.close()


def run_checks(repo, tips, known, what):
    """Checks the commits under <tips> that <known> lacks; raises Failure with the findings."""
    git = ex.Git(repo)
    rules = [(name, re.compile(pattern)) for name, pattern in ex.GENERIC_RULES] + ex.load_deny(repo)
    checker = Checker(git, rules, ex.ForeignCommits.of(repo))
    try:
        for tip in tips:
            checker.collect(tip, known)
        complete = checker.count() < MAX_SHOWN and checker.check_changes()
    finally:
        checker.close()
    findings = checker.findings()
    if findings:
        for line in findings[:MAX_SHOWN]:
            ex.say(line)
        if len(findings) > MAX_SHOWN:
            ex.say(f"  … and {len(findings) - MAX_SHOWN} more")
        unchecked = "" if complete else "; it stopped before checking every change"
        ex.fail(f"{len(findings)} finding(s) in the {len(checker.commits)} commit(s) {what}{unchecked}")
    return len(checker.commits)


def check_push(repo, remote, url, text):
    git = ex.Git(repo)
    common = git.text("rev-parse", "--path-format=absolute", "--git-common-dir", check=False)
    if not os.path.isabs(common):
        ex.fail(f"{repo} is not in a git repository")
    updates = parse_updates(text)
    if url in private_remotes(common):
        ex.say(f"check-push: {remote} is listed in info/{PRIVATE_REMOTES}; not checked")
        return
    tips = [update[1] for update in updates if not scan.is_zero(update[1])]
    known = remote_known(git, remote, url, updates) if tips else []
    count = run_checks(repo, tips, known, f"{remote} does not have yet; nothing is pushed")
    ex.say(f"check-push: {count} new commit(s) for {remote} pass the checks")


def main(arguments):
    parser = argparse.ArgumentParser(prog="check-push")
    parser.add_argument("--repo", required=True)
    parser.add_argument("remote")
    parser.add_argument("url")
    options = parser.parse_args(arguments)
    try:
        check_push(options.repo, options.remote, options.url, sys.stdin.read())
    except ex.Failure as error:
        print(f"check-push: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
