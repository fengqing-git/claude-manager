"""The checks of one commit about to become public, for push_check.py: who made it, what its
message says, which paths it touches and what its changes add. Each commit is judged by its own
changes against its parents, never by rebuilding its whole tree. docs/release.md lists the rules.
"""

import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import export_public as ex  # noqa: E402

# The co-author trailer Claude Code adds to every commit it makes.
CLAUDE_EMAIL = "noreply@anthropic.com"
PRIVATE_IP = (r"(?:10(?:\.\d{1,3}){3}|192\.168(?:\.\d{1,3}){2}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d{1,3}){2}"
              r"|169\.254(?:\.\d{1,3}){2}|100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])(?:\.\d{1,3}){2})")
INTERNAL_HOST = r"(?:[A-Za-z0-9-]+\.)+(?:lan|internal|intranet|corp|localdomain|home\.arpa)"
# A URL or git address on a private network: scheme://host, user@host:path or address:port.
INTERNAL_URL = re.compile(
    rf"\b[a-z][a-z0-9+.-]*://(?:[^\s/@]*@)?(?:{PRIVATE_IP}|{INTERNAL_HOST})(?![\w.-])"
    rf"|\b[\w.+-]+@(?:{PRIVATE_IP}|{INTERNAL_HOST}):"
    rf"|\b{PRIVATE_IP}:\d{{2,5}}\b", re.IGNORECASE)
PERSON = re.compile(r"(.*) <(.*)> (\d+) ([+-]\d{4})")
GITLINK = "160000"


def is_zero(sha):
    return re.fullmatch(r"0+", sha) is not None


class Objects:
    """One `git cat-file --batch` for every object a check reads."""

    def __init__(self, git):
        self.process = subprocess.Popen(["git", *git.options, "-C", git.folder, "cat-file", "--batch"],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, env=ex.git_env())

    def read(self, sha):
        """(type, bytes) of <sha>, or (None, b"") when the repository lacks it."""
        self.process.stdin.write(sha.encode("ascii") + b"\n")
        self.process.stdin.flush()
        header = self.process.stdout.readline().split()
        if len(header) != 3:
            return None, b""
        data = self.process.stdout.read(int(header[2]))
        self.process.stdout.read(1)
        return header[1].decode("ascii"), data

    def close(self):
        self.process.stdin.close()
        self.process.stdout.close()
        self.process.wait()


class Commit:
    def __init__(self, sha, data):
        head, _, body = data.partition(b"\n\n")
        self.sha = sha
        self.parents, self.people = [], {}
        for line in head.decode("utf-8", "replace").split("\n"):
            key, _, value = line.partition(" ")
            if key == "parent":
                self.parents.append(value)
            elif key in ("author", "committer", "tagger"):
                match = PERSON.fullmatch(value)
                self.people[key] = (match.group(1), match.group(2)) if match else (value, "")
        self.message = body.decode("utf-8", "replace")


def people_findings(item, foreign):
    """Author and committer (or tagger) must be zoefix unless the commit is approved by SHA."""
    if foreign.approves(item.sha):
        return []
    found = []
    for role, (name, email) in sorted(item.people.items()):
        if (name, email) != (ex.IDENTITY_NAME, ex.IDENTITY_EMAIL):
            found.append(f"{role}: {name} <{email}>; only {ex.IDENTITY_NAME} <{ex.IDENTITY_EMAIL}> may appear")
    return found


def message_findings(item, rules, foreign):
    """Secrets, private patterns, addresses and private-network URLs in a commit or tag message.
    An approved foreign commit may repeat its own author's and committer's addresses."""
    text = item.message
    own = {email for _, email in item.people.values()} if item.sha in foreign.reasons else set()
    found = []
    for name, regex in rules:
        found += [(match.start(), name, match.group(0)) for match in regex.finditer(text)]
    for match in ex.EMAIL.finditer(text):
        address = match.group(0)
        if address.lower() != CLAUDE_EMAIL and address not in own and not ex.is_benign_email(text, match):
            found.append((match.start(), "email", address))
    found += [(match.start(), "internal-url", match.group(0)) for match in INTERNAL_URL.finditer(text)]
    return [f"message:{ex.line_of(text, index)}: {rule}: {ex.shown(rule, what)}"
            for index, rule, what in sorted(found)]


def raw_diff(git, old, new):
    """{path: (status, old mode, new mode, old blob, new blob)} between two tree-ishes."""
    tokens = git.run("diff-tree", "-r", "-z", "--no-renames", old, new).stdout.split(b"\0")
    changes, index = {}, 0
    while index + 1 < len(tokens):
        meta = tokens[index].decode("ascii", "replace")
        if not meta.startswith(":"):
            index += 1
            continue
        old_mode, new_mode, old_sha, new_sha, status = meta[1:].split(" ")
        changes[tokens[index + 1].decode("utf-8", "replace")] = (status, old_mode, new_mode, old_sha, new_sha)
        index += 2
    return changes


def changed_paths(git, commit, empty_tree):
    """The paths <commit> changes against every parent (a merge's own resolutions and nothing it
    merely carries over): {path: (new mode, new blob, [(old mode, old blob) per parent])}."""
    diffs = [raw_diff(git, parent, commit.sha) for parent in commit.parents or [empty_tree]]
    paths = set(diffs[0]).intersection(*diffs[1:])
    return {path: (diffs[0][path][2], diffs[0][path][4], [(diff[path][1], diff[path][3]) for diff in diffs])
            for path in sorted(paths)}


def added_findings(path, new, olds, rules):
    """Leak-scan findings in what <new> adds to its <olds>: lines no parent's version has, or for
    binary files, findings no parent's version has. File-name findings count when the file is new."""
    if b"\0" in new[:8192]:
        seen = {(rule, what) for old in olds for _, rule, what in ex.scan_file(path, old, rules, {})}
        found = [item for item in ex.scan_file(path, new, rules, {}) if (item[1], item[2]) not in seen]
    else:
        known = set()
        for old in olds:
            known.update(old.decode("utf-8", "replace").split("\n"))
        lines = new.decode("utf-8", "replace").split("\n")
        masked = "\n".join("" if line in known else line for line in lines)
        found = ex.scan_file(path, masked.encode("utf-8"), rules, {})
    return [item for item in found if item[0] or not olds]


class Context:
    """The exclude list and allowlist a commit is judged by: those of the tip being pushed."""

    def __init__(self, git, tip):
        texts = {}
        for name in (ex.EXCLUDE_FILE, ex.ALLOW_FILE):
            result = git.run("show", f"{tip}:{name}", check=False)
            if result.returncode != 0:
                ex.fail(f"{tip[:12]} has no {name}; only branches of the public repository can be pushed")
            texts[name] = result.stdout.decode("utf-8")
        self.excludes = ex.Excludes(texts[ex.EXCLUDE_FILE])
        self.allowances = ex.Allowances(texts[ex.ALLOW_FILE])


def change_findings(git, objects, commit, context, rules, empty_tree):
    """Private paths the commit touches and leaks in what it adds."""
    found = []
    for path, (mode, sha, olds) in changed_paths(git, commit, empty_tree).items():
        root = context.excludes.root(path)
        if root:
            found.append(f"{path}: private-path: {ex.EXCLUDE_FILE} keeps {root} private")
            continue
        if is_zero(sha) or mode == GITLINK:
            continue
        new = objects.read(sha)[1]
        before = [objects.read(old)[1] for old_mode, old in olds if not is_zero(old) and old_mode != GITLINK]
        for line, rule, what in added_findings(path, new, before, rules):
            if not context.allowances.allows(path, what):
                found.append(f"{f'{path}:{line}' if line else path}: {rule}: {ex.shown(rule, what)}")
    return found
