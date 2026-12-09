"""Exports a private revision to the public repository and pushes it, for export-public.sh.

The public repository gets one new commit per export, by zoefix only and without trailers; its
tree is `git archive` of the private revision without the paths in public-exclude.txt, and only
after the leak checks pass. The only other commits its main may hold are the ones the owner
approved by full SHA in public-foreign-commits.txt. Python's standard library only. Since the
work moved to GitHub this makes the bridge commit only; push_check.py checks the everyday pushes
with the same scan. docs/release.md describes the steps.
"""

import argparse
import datetime
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path

IDENTITY_NAME = "zoefix"
IDENTITY_EMAIL = "277453498+zoefix@users.noreply.github.com"
REMOTE = "https://github.com/zoefix/claude-manager.git"
DEFAULT_PUBLIC = "/Volumes/Data/Developer/rust/claude-manager-public"
EXCLUDE_FILE = "scripts/release/public-exclude.txt"
ALLOW_FILE = "scripts/release/public-allow.txt"
DENY_FILE = "scripts/release/public-deny.txt"
FOREIGN_FILE = "scripts/release/public-foreign-commits.txt"
# The deny list's private home, in the git common dir's info/ (docs/release.md), or this file.
DENY_NAME = "public-deny.txt"
DENY_ENV = "CM_PUBLIC_DENY"
# Test-only: a local bare repository standing in for GitHub, and the gh login to assume with it.
TEST_REMOTE = "CM_EXPORT_TEST_REMOTE"
TEST_LOGIN = "CM_EXPORT_TEST_GH_LOGIN"

LOCAL_CONFIG = {"core.repositoryformatversion", "core.filemode", "core.bare", "core.logallrefupdates",
                "core.ignorecase", "core.precomposeunicode", "user.name", "user.email",
                "remote.origin.url", "remote.origin.fetch", "branch.main.remote", "branch.main.merge"}
TRAILER_WORDS = re.compile(r"(?im)^[ \t]*(co-authored-by|signed-off-by|acked-by|reviewed-by|tested-by|"
                           r"reported-by|helped-by|suggested-by|cc)[ \t]*:")
SAFE_GH = re.compile(r"/[A-Za-z0-9._/+-]+")
# Files where a quoted folder name is a path: workspace and package manifests.
MANIFESTS = frozenset({"Cargo.toml", "package.json", "pnpm-workspace.yaml"})
ASCII_PATH = frozenset("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-.")
SECRET_RULES = {"private-key", "github-token", "anthropic-key", "aws-key", "slack-token", "turnstile-key",
                "cloudflare-token"}

GENERIC_RULES = [
    ("private-key", r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----"),
    ("github-token", r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})"),
    ("anthropic-key", r"\bsk-ant-[A-Za-z0-9_-]{8,}"),
    ("aws-key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
    ("slack-token", r"\bxox[abposr]-[A-Za-z0-9-]{8,}"),
    ("turnstile-key", r"\b0x4AAAAAAA[A-Za-z0-9_-]{8,}"),
    ("cloudflare-token", r"(?i)\b(?:cloudflare|cf)_(?:api_)?(?:token|key)[\"']?\s*[:=]\s*[\"']?[A-Za-z0-9_-]{30,}"),
    ("feedback-report", r"回報\s*(?=[A-Z0-9]{0,7}[A-Z])[A-Z0-9]{8}(?![A-Za-z0-9])"),
    ("feedback-report", r"(?i:\breports?|\bfeedback)[ \t:#(]*(?=[A-Z0-9]{0,7}[0-9])(?=[A-Z0-9]{0,7}[A-Z])"
                        r"[A-Z0-9]{8}(?![A-Za-z0-9])"),
]
GENERIC_NAMES = frozenset(name for name, _ in GENERIC_RULES)
EMAIL = re.compile(r"(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@((?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,24})"
                   r"(?![A-Za-z0-9-]|\.[A-Za-z0-9])")
# Example and reserved names, SSH protocol names written like addresses (aes128-gcm@openssh.com)
# and image names for high-resolution screens (icon@2x.png).
BENIGN_DOMAINS = re.compile(r"(?:.+\.)?(?:example\.(?:com|net|org)|[^.]+\.(?:example|test|invalid|localhost|local)"
                            r"|example|openssh\.com|libssh\.org)|[0-9]x\.(?:png|jpe?g|gif|webp)", re.IGNORECASE)
# License and notice texts quote their authors' published addresses.
LICENSE_TEXT = re.compile(r"(?i)(?:^|/)(?:licen[cs]e|copying|notice|third[-_]party)[^/]*$")
ENV_FILE = re.compile(r"(?:^|/)\.env(?:\.[^/]*)?$")
KEY_FILE = re.compile(r"(?:\.(?:pem|p12|pfx|key|jks|keystore)|(?:^|/)id_(?:rsa|dsa|ecdsa|ed25519))$")


class Failure(Exception):
    pass


def fail(message):
    raise Failure(message)


def say(message):
    print(message, file=sys.stderr)


# ---- path patterns ----

def glob_regex(pattern):
    """A .gitignore-style glob over a slash-separated path, as a regex for the whole path."""
    out, index = [], 0
    while index < len(pattern):
        if pattern.startswith("**/", index):
            out.append("(?:.*/)?")
            index += 3
        elif pattern.startswith("**", index):
            out.append(".*")
            index += 2
        elif pattern[index] == "*":
            out.append("[^/]*")
            index += 1
        elif pattern[index] == "?":
            out.append("[^/]")
            index += 1
        else:
            out.append(re.escape(pattern[index]))
            index += 1
    return "".join(out)


class Excludes:
    """The patterns of public-exclude.txt."""

    def __init__(self, text):
        self.rules = []
        for number, raw in enumerate(text.splitlines(), 1):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            if line[0] == "!" or any(char in line for char in "[\\") or line in ("/", "**"):
                fail(f"{EXCLUDE_FILE}:{number}: unsupported pattern {line!r}")
            folder_only = line.endswith("/")
            body = line.rstrip("/")
            anchored = "/" in body
            body = body.lstrip("/")
            regex = glob_regex(body) if anchored else "(?:.*/)?" + glob_regex(body)
            self.rules.append((re.compile(regex), folder_only))
        if not self.rules:
            fail(f"{EXCLUDE_FILE} lists nothing")

    def root(self, path):
        """The shallowest folder or file that excludes <path>, or None when it is kept."""
        parts = path.split("/")
        for depth in range(1, len(parts) + 1):
            candidate = "/".join(parts[:depth])
            is_folder = depth < len(parts)
            for regex, folder_only in self.rules:
                if (is_folder or not folder_only) and regex.fullmatch(candidate):
                    return candidate
        return None


class Allowances:
    """public-allow.txt: <path glob> TAB <regex the finding matches> TAB <reason>."""

    def __init__(self, text):
        self.entries = []
        for number, raw in enumerate(text.splitlines(), 1):
            if not raw.strip() or raw.lstrip().startswith("#"):
                continue
            fields = raw.split("\t")
            if len(fields) != 3 or not all(field.strip() for field in fields):
                fail(f"{ALLOW_FILE}:{number}: expected <path>, <pattern> and <reason> separated by tabs")
            path, pattern, reason = (field.strip() for field in fields)
            try:
                self.entries.append({"line": number, "path": re.compile(glob_regex(path.lstrip("/"))),
                                     "pattern": re.compile(pattern), "reason": reason, "used": 0})
            except re.error as error:
                fail(f"{ALLOW_FILE}:{number}: {error}")

    def allows(self, path, found):
        for entry in self.entries:
            if entry["path"].fullmatch(path) and entry["pattern"].search(found):
                entry["used"] += 1
                return True
        return False

    def unused(self):
        return [entry["line"] for entry in self.entries if not entry["used"]]


class ForeignCommits:
    """public-foreign-commits.txt: <full commit SHA> TAB <YYYY-MM-DD> TAB <reason>, the commits on
    the public main the owner approved although they are not by zoefix alone or have trailers
    (pull requests merged on GitHub). Read from the private checkout, never from a public tree."""

    def __init__(self, text):
        self.reasons = {}
        self.announced = set()
        for number, raw in enumerate(text.splitlines(), 1):
            if not raw.strip() or raw.lstrip().startswith("#"):
                continue
            fields = raw.split("\t")
            if len(fields) != 3 or not all(field.strip() for field in fields):
                fail(f"{FOREIGN_FILE}:{number}: expected <commit>, <date> and <reason> separated by tabs")
            sha, day, reason = (field.strip() for field in fields)
            if not re.fullmatch(r"[0-9a-f]{40}", sha):
                fail(f"{FOREIGN_FILE}:{number}: {sha!r} is not a full lowercase commit SHA")
            try:
                if not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", day):
                    raise ValueError(day)
                datetime.date.fromisoformat(day)
            except ValueError:
                fail(f"{FOREIGN_FILE}:{number}: {day!r} is not a date (YYYY-MM-DD)")
            if sha in self.reasons:
                fail(f"{FOREIGN_FILE}:{number}: {sha[:12]} is listed twice")
            self.reasons[sha] = f"{day}, {reason}"

    @classmethod
    def of(cls, private):
        """The private checkout's list; none approved when it has no list."""
        path = Path(private, FOREIGN_FILE)
        return cls(path.read_text(encoding="utf-8") if path.is_file() else "")

    def approves(self, sha):
        if sha not in self.reasons:
            return False
        if sha not in self.announced:
            self.announced.add(sha)
            say(f"note: {sha[:12]} is not zoefix's own; approved in {FOREIGN_FILE} ({self.reasons[sha]})")
        return True


def deny_rules(text, where=DENY_FILE):
    rules = []
    for number, raw in enumerate(text.splitlines(), 1):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        name, _, pattern = raw.partition("\t")
        if not name.strip() or not pattern.strip():
            fail(f"{where}:{number}: expected <name> TAB <pattern>")
        try:
            rules.append((name.strip(), re.compile(pattern.strip())))
        except re.error as error:
            fail(f"{where}:{number}: {error}")
    if not rules:
        fail(f"{where} lists nothing")
    return rules


def private_deny_path(folder):
    """Where the deny list lives outside version control: $CM_PUBLIC_DENY, else
    <git common dir>/info/public-deny.txt of <folder>'s repository."""
    override = os.environ.get(DENY_ENV)
    if override is not None:
        if not os.path.isabs(override):
            fail(f"{DENY_ENV} must be an absolute path")
        return Path(override)
    common = Git(folder).text("rev-parse", "--path-format=absolute", "--git-common-dir", check=False)
    if not os.path.isabs(common):
        fail(f"{folder} is not in a git repository")
    return Path(common, "info", DENY_NAME)


def load_deny(folder, tracked=None):
    """The deny rules from the private location. <tracked> is the copy still under version control,
    used only until it moves out (docs/release.md) and never when $CM_PUBLIC_DENY is set."""
    path = private_deny_path(folder)
    if path.is_file():
        return deny_rules(path.read_text(encoding="utf-8"), str(path))
    if tracked is not None and DENY_ENV not in os.environ:
        say(f"note: the deny list is read from the tracked {DENY_FILE}; move it to {path} (docs/release.md)")
        return deny_rules(tracked)
    fail(f"the private deny list {path} is missing; docs/release.md says where it comes from")


# ---- the leak scan ----

def is_benign_email(text, match):
    address, domain = match.group(0), match.group(1)
    if address == IDENTITY_EMAIL or BENIGN_DOMAINS.fullmatch(domain):
        return True
    before = text[max(0, match.start() - 300):match.start()]
    # user:password@host in a URL is not an address
    return re.search(r"://(?:[^\s/@:]*:)?$", before) is not None


def reference_at(text, term, single, manifest=False):
    """Where <text> mentions the path <term> as a path, or -1. A one-segment term counts only
    when it is clearly a path: followed by `/`, a Markdown link target, or (in a manifest) quoted
    on its own."""
    start = 0
    while True:
        index = text.find(term, start)
        if index < 0:
            return -1
        start = index + 1
        end = index + len(term)
        after = text[end:end + 2]
        if after[:1] in ASCII_PATH and after[:1] != "." and after[:1]:
            continue
        if after[:1] == "." and after[1:2] in ASCII_PATH and after[1:2] not in ("", "."):
            continue
        left = index
        if not term.startswith("../"):
            while True:
                if left >= 3 and text[left - 3:left] == "../":
                    left -= 3
                elif left >= 2 and text[left - 2:left] == "./" and text[left - 3:left - 2] != ".":
                    left -= 2
                else:
                    break
        if left > 0 and (text[left - 1] in ASCII_PATH or text[left - 1] == "/"):
            continue
        if single:
            quote = text[index - 1:index] if index else ""
            quoted = manifest and quote in ("\"", "'") and text[end:end + 1] == quote
            linked = text[max(0, left - 2):left] == "]("
            if not (text[end:end + 1] == "/" or quoted or linked):
                continue
        return index


def reference_terms(path, roots):
    """The ways <path> could name an excluded path: relative to its own folder, and from the root.
    A one-segment root is looked for from the root as its children (`a/b` for an excluded `/a/`),
    since names like `.claude/` also mean other things in this code."""
    folder = posixpath.dirname(path) or "."
    terms = {}
    for root, children in roots.items():
        relative = posixpath.relpath(root, folder)
        terms[relative] = "/" not in relative
        for name in ([root] if "/" in root else children):
            terms.setdefault(name, False)
    return terms


def excluded_roots(excluded):
    """{root: the paths one level below it} for the excluded roots and the files under them."""
    roots = {}
    for root, paths in excluded.items():
        roots[root] = sorted({"/".join(path.split("/")[:root.count("/") + 2]) for path in paths if path != root})
    return roots


def line_of(text, index):
    return text.count("\n", 0, index) + 1


def shown(rule, found):
    found = found.replace("\n", " ")
    if rule in SECRET_RULES:
        return found[:14] + "…"
    return found if len(found) <= 80 else found[:77] + "…"


def scan_file(path, data, rules, roots):
    """Findings in one file: (line, rule, text found). The exclude list names the excluded paths
    and the allowlist the fixtures it accepts, so only the private patterns apply to those two."""
    definition = path in (EXCLUDE_FILE, ALLOW_FILE)
    findings = []
    if ENV_FILE.search(path):
        findings.append((0, "env-file", path))
    if KEY_FILE.search(path):
        findings.append((0, "key-file", path))
    binary = b"\0" in data[:8192]
    text = data.decode("latin-1") if binary else data.decode("utf-8", errors="replace")
    for name, regex in rules:
        if definition and name in GENERIC_NAMES:
            continue
        for match in regex.finditer(text):
            findings.append((line_of(text, match.start()), name, match.group(0)))
    if binary or definition:
        return findings
    for match in EMAIL.finditer(text):
        if not LICENSE_TEXT.search(path) and not is_benign_email(text, match):
            findings.append((line_of(text, match.start()), "email", match.group(0)))
    manifest = posixpath.basename(path) in MANIFESTS
    places = set()
    for term, single in sorted(reference_terms(path, roots).items()):
        index = reference_at(text, term, single, manifest)
        if index >= 0 and index not in places:
            places.add(index)
            findings.append((line_of(text, index), "excluded-path", term))
    return findings


def scan(files, rules, roots, allowances):
    """Returns the findings the allowlist does not cover, as printable lines."""
    problems = []
    for path in sorted(files):
        for line, rule, found in scan_file(path, files[path], rules, roots):
            if allowances.allows(path, found):
                continue
            where = f"{path}:{line}" if line else path
            problems.append(f"{where}: {rule}: {shown(rule, found)}")
    return problems


# ---- git ----

def git_env(extra=None):
    """The environment every git and gh call runs in: no global or system git config, no GIT_*
    overrides, no prompts, and gh pinned to github.com."""
    env = {key: value for key, value in os.environ.items()
           if not key.startswith("GIT_") and key not in ("SSH_ASKPASS", "GH_REPO", "GH_HOST")}
    env.update({"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_TERMINAL_PROMPT": "0",
                "GH_HOST": "github.com", "GH_PROMPT_DISABLED": "1", "GH_NO_UPDATE_NOTIFIER": "1",
                "LC_ALL": "C"})
    env.update(extra or {})
    return env


class Git:
    def __init__(self, folder, credential=None, local_remote=False):
        self.folder = str(folder)
        self.options = ["-c", "core.hooksPath=" + os.devnull, "-c", "credential.helper=",
                        "-c", "http.extraHeader=", "-c", "protocol.allow=never",
                        "-c", "protocol.https.allow=always", "-c", "commit.gpgSign=false",
                        "-c", "push.followTags=false"]
        if local_remote:
            self.options += ["-c", "protocol.file.allow=always"]
        if credential:
            self.options += ["-c", f"credential.helper=!'{credential}' auth git-credential"]

    def run(self, *arguments, check=True, data=None, extra_env=None):
        result = subprocess.run(["git", *self.options, "-C", self.folder, *arguments], input=data,
                                capture_output=True, env=git_env(extra_env))
        if check and result.returncode != 0:
            message = result.stderr.decode("utf-8", "replace").strip().splitlines()
            fail(f"git {arguments[0]} failed: {message[-1] if message else 'no message'}")
        return result

    def text(self, *arguments, **options):
        return self.run(*arguments, **options).stdout.decode("utf-8", "replace").strip()


def resolve(private, rev):
    sha = Git(private).text("rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}", check=False)
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        fail(f"{rev!r} is not a commit of {private}")
    return sha


def workspace_version(cargo_toml):
    section = None
    for line in cargo_toml.splitlines():
        header = re.fullmatch(r"\s*\[([^\]]+)\]\s*(?:#.*)?", line)
        if header:
            section = header.group(1).strip()
            continue
        if section == "workspace.package":
            match = re.fullmatch(r'\s*version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*(?:#.*)?', line)
            if match:
                return match.group(1)
    fail("the revision's Cargo.toml has no [workspace.package] version")


def read_archive(private, sha):
    """Every tracked file of <sha>: {path: (bytes, executable)}. Refuses links and odd entries."""
    process = subprocess.Popen(["git", "-C", str(private), "archive", "--format=tar", sha],
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=git_env())
    files = {}
    try:
        with tarfile.open(fileobj=process.stdout, mode="r|") as archive:
            for member in archive:
                name = member.name
                if member.isdir():
                    continue
                parts = name.split("/")
                if name.startswith("/") or any(part in ("", ".", "..") for part in parts) or ".git" in parts:
                    fail(f"the archive has an unexpected path {name!r}")
                if not member.isreg():
                    fail(f"{name} is a link or special file; only plain files are exported")
                files[name] = (archive.extractfile(member).read(), bool(member.mode & 0o111))
    except tarfile.TarError as error:
        fail(f"could not read git archive of {sha}: {error}")
    finally:
        process.stdout.close()
        error = process.stderr.read().decode("utf-8", "replace").strip()
        process.wait()
    if process.returncode != 0:
        fail(f"git archive failed: {error}")
    return files


def check_attributes(files):
    for path, (data, _) in files.items():
        if posixpath.basename(path) == ".gitattributes" and re.search(rb"export-(?:ignore|subst)", data):
            fail(f"{path} uses export-ignore or export-subst, so git archive would not match the tracked files")


def public_tree(private, sha):
    """The files to publish and the excluded paths, after the leak scan passed."""
    files = read_archive(private, sha)
    check_attributes(files)
    for required in (EXCLUDE_FILE, ALLOW_FILE):
        if required not in files:
            fail(f"{sha[:12]} has no {required}")
    excludes = Excludes(files[EXCLUDE_FILE][0].decode("utf-8"))
    if not excludes.root(DENY_FILE):
        fail(f"{EXCLUDE_FILE} must exclude {DENY_FILE}")
    rules = [(name, re.compile(pattern)) for name, pattern in GENERIC_RULES]
    tracked = files[DENY_FILE][0].decode("utf-8") if DENY_FILE in files else None
    rules += load_deny(private, tracked)
    allowances = Allowances(files[ALLOW_FILE][0].decode("utf-8"))
    kept, excluded = {}, {}
    for path, entry in files.items():
        root = excludes.root(path)
        if root:
            excluded.setdefault(root, []).append(path)
        else:
            kept[path] = entry
    problems = scan({path: data for path, (data, _) in kept.items()}, rules, excluded_roots(excluded), allowances)
    if problems:
        for problem in problems:
            say(f"  {problem}")
        fail(f"{len(problems)} finding(s) in the public tree; fix them, or list deliberate test fixtures "
             f"in {ALLOW_FILE} with a reason")
    for line in allowances.unused():
        say(f"note: {ALLOW_FILE}:{line} matched nothing")
    return kept, excluded


# ---- histories ----

def message_trailers(git, message):
    if TRAILER_WORDS.search(message):
        return True
    parsed = git.run("interpret-trailers", "--parse", "--no-divider", data=message.encode("utf-8"))
    return bool(parsed.stdout.strip())


def check_history(git, ref, what, foreign):
    """Every commit reachable from <ref> is by zoefix alone and has no trailers, or is one that
    <foreign> lists by its full SHA."""
    log = git.run("log", "--format=%H%x1f%an%x1f%ae%x1f%cn%x1f%ce%x1f%B%x1e", ref).stdout.decode("utf-8", "replace")
    count = 0
    for record in log.split("\x1e"):
        record = record.lstrip("\n")
        if not record:
            continue
        sha, author, author_email, committer, committer_email, message = record.split("\x1f", 5)
        count += 1
        if foreign.approves(sha):
            continue
        people = {(author, author_email), (committer, committer_email)}
        if people != {(IDENTITY_NAME, IDENTITY_EMAIL)}:
            names = ", ".join(sorted(f"{name} <{email}>" for name, email in people))
            fail(f"{what} has {sha[:12]} by {names}; only {IDENTITY_NAME} <{IDENTITY_EMAIL}> may appear")
        if message_trailers(git, message):
            fail(f"{what} has {sha[:12]} with trailer lines; public commits have none")
    return count


def local_config(git, remotes):
    """The public repository's own config may hold only its identity, origin and main, and origin
    must be one of <remotes> (after any URL rewriting git would do)."""
    listed = git.text("config", "--local", "--list", "-z", check=False)
    values = {}
    for item in filter(None, listed.split("\0")):
        key, _, value = item.partition("\n")
        values.setdefault(key.lower(), []).append(value)
    extra = sorted(key for key in values if key not in {name.lower() for name in LOCAL_CONFIG})
    if extra:
        fail(f"{git.folder} has git settings an export never makes: {', '.join(extra)}")
    if values.get("user.name") != [IDENTITY_NAME] or values.get("user.email") != [IDENTITY_EMAIL]:
        fail(f"{git.folder} is not set up as {IDENTITY_NAME} <{IDENTITY_EMAIL}>")
    urls = git.text("remote", "get-url", "--all", "origin", check=False).splitlines()
    pushes = git.text("remote", "get-url", "--push", "--all", "origin", check=False).splitlines()
    if len(urls) != 1 or urls != pushes or urls[0] not in remotes:
        shown_urls = ", ".join(sorted(set(urls + pushes))) or "missing"
        fail(f"{git.folder}'s origin is {shown_urls}, not {' or '.join(sorted(remotes))}")


def test_remote():
    """The local bare repository tests push to instead of GitHub, or None."""
    remote = os.environ.get(TEST_REMOTE)
    if remote is None:
        if TEST_LOGIN in os.environ:
            fail(f"{TEST_LOGIN} only applies together with {TEST_REMOTE}")
        return None
    path = Path(remote)
    if not path.is_absolute() or ":" in remote or not (path / "HEAD").is_file() or not (path / "objects").is_dir():
        fail(f"{TEST_REMOTE} must be the absolute path of a local bare repository")
    return str(path)


# ---- export ----

def open_public(public, create):
    folder = Path(public)
    git = Git(folder)
    if not folder.exists():
        if not create:
            fail(f"there is no public repository at {folder}; export first")
        folder.mkdir(parents=True)
        git.run("init", "--quiet", "--template=", "-b", "main")
        git.run("config", "user.name", IDENTITY_NAME)
        git.run("config", "user.email", IDENTITY_EMAIL)
        git.run("remote", "add", "origin", REMOTE)
        say(f"Created the public repository {folder} (origin {REMOTE})")
    elif not (folder / ".git").is_dir():
        fail(f"{folder} exists but is not a git repository with its own .git folder")
    return git


def public_head(git):
    branch = git.text("symbolic-ref", "--quiet", "HEAD", check=False)
    if branch != "refs/heads/main":
        fail(f"{git.folder} is on {branch or 'a detached HEAD'}, not main")
    return git.text("rev-parse", "--verify", "--quiet", "HEAD", check=False) or None


def mirror(public, staging):
    for entry in Path(public).iterdir():
        if entry.name == ".git":
            continue
        if entry.is_dir() and not entry.is_symlink():
            shutil.rmtree(entry)
        else:
            entry.unlink()
    for entry in Path(staging).iterdir():
        os.replace(entry, Path(public) / entry.name)


def stage(kept, staging):
    for path, (data, executable) in kept.items():
        target = Path(staging, *path.split("/"))
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        target.chmod(0o755 if executable else 0o644)


def checked_message(message, version):
    message = message if message is not None else f"Claude Manager {version}"
    message = message.strip()
    if not message or "\0" in message or len(message) > 4000:
        fail("the commit message is empty or not plain text")
    return message


def export(private, public, rev, message):
    sha = resolve(private, rev)
    version = workspace_version(Git(private).text("show", f"{sha}:Cargo.toml"))
    message = checked_message(message, version)
    if message_trailers(Git(private), message):
        fail("the commit message has trailer lines; public commits have none")
    kept, excluded = public_tree(private, sha)
    if not kept:
        fail("the public tree would be empty")
    say(f"{sha[:12]}: {len(kept)} files to publish; left out {sum(map(len, excluded.values()))} "
        f"under {len(excluded)} private paths")
    foreign = ForeignCommits.of(private)
    git = open_public(public, create=True)
    local_config(git, {REMOTE, test_remote() or REMOTE})
    head = public_head(git)
    if head:
        check_history(git, "HEAD", "the public main", foreign)
    changes = git.text("status", "--porcelain", "--untracked-files=all")
    if changes:
        fail(f"{public} has uncommitted changes; commit or remove them first:\n{changes}")
    parent = Path(public).resolve().parent
    staging = tempfile.mkdtemp(prefix=".cm-export-", dir=str(parent))
    try:
        stage(kept, staging)
        mirror(public, staging)
    finally:
        shutil.rmtree(staging, ignore_errors=True)
    git.run("add", "--all", "--force", "--", ".")
    if git.run("diff", "--cached", "--quiet", check=False).returncode == 0:
        fail(f"nothing changed: the public main already has the tree of {sha[:12]}")
    # In UTC, so public commits do not tell where this Mac is.
    now = f"{int(time.time())} +0000"
    people = {"GIT_AUTHOR_NAME": IDENTITY_NAME, "GIT_AUTHOR_EMAIL": IDENTITY_EMAIL, "GIT_AUTHOR_DATE": now,
              "GIT_COMMITTER_NAME": IDENTITY_NAME, "GIT_COMMITTER_EMAIL": IDENTITY_EMAIL, "GIT_COMMITTER_DATE": now}
    git.run("commit", "--quiet", "--no-verify", "--cleanup=verbatim", "-F", "-",
            data=(message + "\n").encode("utf-8"), extra_env=people)
    new = git.text("rev-parse", "HEAD")
    check_history(git, "HEAD", "the public main", foreign)
    listed = git.run("ls-files", "-z").stdout.decode("utf-8").split("\0")
    if sorted(filter(None, listed)) != sorted(kept):
        fail(f"the new commit {new[:12]} does not hold exactly the exported files")
    say(f"Committed {new} to {public}: {message.splitlines()[0]}")
    say("Push it with: scripts/release/export-public.sh push   (only with the owner's consent)")
    print(new)


def check(private, rev):
    sha = resolve(private, rev)
    ForeignCommits.of(private)
    kept, excluded = public_tree(private, sha)
    say(f"{sha[:12]}: {len(kept)} files would be published; the leak checks pass. Left out:")
    for root in sorted(excluded):
        say(f"  {root} ({len(excluded[root])} files)")


# ---- push ----

def github_login(gh):
    if TEST_LOGIN in os.environ:
        return os.environ[TEST_LOGIN]
    result = subprocess.run([gh, "api", "user", "--jq", ".login"], capture_output=True, env=git_env())
    return result.stdout.decode("utf-8", "replace").strip() if result.returncode == 0 else ""


def remote_main(git, remote):
    listed = git.text("ls-remote", "--heads", remote, "refs/heads/main")
    if not listed:
        return None
    sha = listed.split()[0]
    git.run("fetch", "--quiet", "--no-tags", remote, "+refs/heads/main:refs/remotes/origin/main")
    if git.text("rev-parse", "refs/remotes/origin/main") != sha:
        fail("the remote main moved while it was fetched; run again")
    return sha


def rescan(private, git, head):
    """The tree about to be pushed passes the same checks as an export."""
    files = {path: data for path, (data, _) in read_archive(git.folder, head).items()}
    for required in (EXCLUDE_FILE, ALLOW_FILE):
        if required not in files:
            fail(f"the public main has no {required}")
    tracked = Path(private, DENY_FILE)
    rules = [(name, re.compile(pattern)) for name, pattern in GENERIC_RULES]
    rules += load_deny(private, tracked.read_text(encoding="utf-8") if tracked.is_file() else None)
    excludes = Excludes(files[EXCLUDE_FILE].decode("utf-8"))
    private_paths = sorted(path for path in files if excludes.root(path))
    if private_paths:
        fail(f"the public main at {head[:12]} holds private paths: {', '.join(private_paths[:5])}")
    problems = scan(files, rules, {}, Allowances(files[ALLOW_FILE].decode("utf-8")))
    if problems:
        for problem in problems:
            say(f"  {problem}")
        fail(f"{len(problems)} finding(s) in the public main at {head[:12]}; it is not pushed")


def push(private, public, gh):
    local = test_remote()
    remote = local or REMOTE
    if not local and (not gh or not SAFE_GH.fullmatch(gh) or not os.access(gh, os.X_OK)):
        fail(f"gh must be an absolute path to the GitHub CLI, not {gh!r}")
    login = github_login(gh)
    if login != IDENTITY_NAME:
        fail(f"gh is signed in as {login or 'no one'}, not {IDENTITY_NAME}; make {IDENTITY_NAME} gh's active "
             "account yourself, then run again")
    if not Path(public, ".git").is_dir():
        fail(f"there is no public repository at {public}; export first")
    git = Git(public, credential=None if local else gh, local_remote=bool(local))
    local_config(git, {remote})
    head = public_head(git)
    if not head:
        fail(f"{public} has no commits; export first")
    foreign = ForeignCommits.of(private)
    count = check_history(git, "refs/heads/main", "the public main", foreign)
    rescan(private, git, head)
    theirs = remote_main(git, remote)
    if theirs == head:
        say(f"{remote} already has {head}")
        print(head)
        return
    if theirs:
        check_history(git, "refs/remotes/origin/main", "the remote main", foreign)
        if git.run("merge-base", "--is-ancestor", theirs, head, check=False).returncode != 0:
            fail(f"the remote main {theirs[:12]} is not an ancestor of ours {head[:12]}; nothing is forced")
    # An approved commit the remote does not have yet would become public with this push, and no
    # export scanned its tree.
    for sha in git.text("rev-list", head, *([f"^{theirs}"] if theirs else [])).split():
        if sha != head and sha in foreign.reasons:
            rescan(private, git, sha)
    if login != github_login(gh):
        fail("gh's account changed during the checks")
    git.run("push", "--porcelain", "--no-verify", remote, f"{head}:refs/heads/main")
    pushed = git.text("ls-remote", "--heads", remote, "refs/heads/main").split()
    if not pushed or pushed[0] != head:
        fail(f"the push did not leave main at {head}")
    say(f"Pushed main at {head} ({count} public commits in all)")
    say(f"Next: ./release.sh <version> --commit {head} --dry-run, then without --dry-run")
    print(head)


def main(arguments):
    prog = os.environ.get("CM_RELEASE_PROG", "export-public")
    parser = argparse.ArgumentParser(prog=prog)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("export", "check", "push"):
        command = commands.add_parser(name)
        command.add_argument("--private", required=True)
        if name != "check":
            command.add_argument("--public", default=os.environ.get("CM_PUBLIC_REPO") or DEFAULT_PUBLIC)
        if name != "push":
            command.add_argument("--rev", default="HEAD")
        if name == "export":
            command.add_argument("--message")
        if name == "push":
            command.add_argument("--gh", default=shutil.which("gh") or "")
    options = parser.parse_args(arguments)
    try:
        if options.command == "export":
            export(options.private, options.public, options.rev, options.message)
        elif options.command == "check":
            check(options.private, options.rev)
        else:
            push(options.private, options.public, options.gh)
    except Failure as error:
        print(f"{prog}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
