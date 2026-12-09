"""Offline tests: `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`.

Pushes go to a local bare repository through the test-only CM_EXPORT_TEST_REMOTE and
CM_EXPORT_TEST_GH_LOGIN; nothing here talks to GitHub or runs the real gh.
"""

import contextlib
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import export_public as ex  # noqa: E402

HERE = Path(__file__).resolve().parent
HELPER = HERE / "export_public.py"
SCRIPT = HERE / "export-public.sh"
ZOEFIX = {"GIT_AUTHOR_NAME": ex.IDENTITY_NAME, "GIT_AUTHOR_EMAIL": ex.IDENTITY_EMAIL,
          "GIT_COMMITTER_NAME": ex.IDENTITY_NAME, "GIT_COMMITTER_EMAIL": ex.IDENTITY_EMAIL}
# A pull request merged on GitHub: its author, committed by GitHub.
MERGED = {"GIT_AUTHOR_NAME": "Contributor", "GIT_AUTHOR_EMAIL": "contributor@example.com",
          "GIT_COMMITTER_NAME": "GitHub", "GIT_COMMITTER_EMAIL": "noreply@example.com",
          "GIT_AUTHOR_DATE": "1796290326 +0800", "GIT_COMMITTER_DATE": "1796290326 -0800"}
# What the scan must find, put together here so this file itself holds none of it.
KEY_HEADER = "-----BEGIN " + "OPENSSH PRIVATE KEY-----"
TOKEN = "gh" + "p_" + "Ab1" * 12
CODENAME = "blue" + "-heron"
AT = "@"
OUTSIDER = f"someone{AT}company.io"

EXCLUDES = """# private
/NOTES.md
/private/
/scripts/release/public-deny.txt
/tools/**/evidence/
__pycache__/
"""
FILES = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "0.9.1"\n',
    "README.md": "# App\n\nSee `src/lib.rs`. Mail dev@example.com.\n",
    "src/lib.rs": "pub fn answer() -> u32 {\n    42\n}\n",
    "tools/a/tool.py": "print('tool')\n",
    "tools/a/evidence/run.json": '{"machine": "lab"}\n',
    "tools/a/__pycache__/tool.cpython-314.pyc": "\0bytecode",
    "private/plan.md": "the plan\n",
    "NOTES.md": "notes\n",
    "scripts/release/public-exclude.txt": EXCLUDES,
    "scripts/release/public-allow.txt": "# fixtures\n",
    ex.DENY_FILE: f"codename\t{CODENAME}\n",
}
PUBLISHED = {"Cargo.toml", "README.md", "src/lib.rs", "tools/a/tool.py", "run.sh",
             "scripts/release/public-exclude.txt", "scripts/release/public-allow.txt"}


def git(folder, *arguments, env=None, data=None, check=True):
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    environment.update({"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
                        "GIT_AUTHOR_NAME": "Private Dev", "GIT_AUTHOR_EMAIL": "dev@example.com",
                        "GIT_COMMITTER_NAME": "Private Dev", "GIT_COMMITTER_EMAIL": "dev@example.com"})
    environment.update(env or {})
    result = subprocess.run(["git", "-c", "init.defaultBranch=main", "-c", "commit.gpgSign=false",
                             "-c", "protocol.file.allow=always", "-C", str(folder), *arguments],
                            capture_output=True, text=True, env=environment, input=data)
    if check and result.returncode != 0:
        raise AssertionError(f"git {' '.join(arguments)}: {result.stderr}")
    return result.stdout.strip()


def rules():
    generic = [(name, re.compile(pattern)) for name, pattern in ex.GENERIC_RULES]
    return generic + ex.deny_rules(f"codename\t{CODENAME}\n")


def found(path, text, roots=None):
    return [(rule, what) for _, rule, what in ex.scan_file(path, text.encode("utf-8"), rules(), roots or {})]


class Patterns(unittest.TestCase):
    def test_exclusions_follow_gitignore_rules(self):
        excludes = ex.Excludes(EXCLUDES + "*.pyc\n")
        cases = {"NOTES.md": "NOTES.md", "docs/NOTES.md": None, "private/a/b.md": "private",
                 "privateer.md": None, "src/private/x": None, "tools/a/b/evidence/x.json": "tools/a/b/evidence",
                 "tools/evidence/x": "tools/evidence", "evidence/x": None, "x/__pycache__/m.pyc": "x/__pycache__",
                 "a/m.pyc": "a/m.pyc", "a/m.py": None, ex.DENY_FILE: ex.DENY_FILE}
        for path, root in cases.items():
            self.assertEqual(excludes.root(path), root, path)

    def test_patterns_it_cannot_honour_are_refused(self):
        for bad in ("!keep.md", "[ab].md", "a\\b", "/", "# only a comment"):
            with self.assertRaises(ex.Failure, msg=bad):
                ex.Excludes(bad)


class Scan(unittest.TestCase):
    def test_finds_keys_tokens_and_the_private_patterns(self):
        text = "\n".join([KEY_HEADER, TOKEN, "sk-ant-" + "api03-abcdefghijkl", "AKIA" + "ABCDEFGHIJKLMNOP",
                          "xoxb-" + "1234567890-abc", "0x4AAAAAAA" + "BBBBBBBBBB", f"the {CODENAME} build",
                          "CLOUDFLARE_API_TOKEN=" + "a" * 40])
        rules_found = {rule for rule, _ in found("src/a.rs", text)}
        self.assertEqual(rules_found, {"private-key", "github-token", "anthropic-key", "aws-key", "slack-token",
                                       "turnstile-key", "cloudflare-token", "codename"})
        self.assertEqual(found("src/a.rs", "ghp_short and sk-ant and AKIA123"), [])

    def test_only_example_addresses_and_zoefix_may_appear(self):
        allowed = ["dev@example.com", "x@sub.example.org", "Seat@Example.COM", ex.IDENTITY_EMAIL,
                   "aes128-gcm@openssh.com", "https://user:pw@host.io/x", "ssh://git@github.com/a",
                   "icon_16x16@2x.png", "pi@raspberrypi.local", "a@b.test", "version:3@3.11.9.chromium.38"]
        for text in allowed:
            self.assertEqual(found("src/a.rs", text), [], text)
        for text in (OUTSIDER, f"12345+someone{AT}users.noreply.github.com", f"a.b{AT}mail.co.uk"):
            self.assertEqual([rule for rule, _ in found("src/a.rs", text)], ["email"], text)
        for path in ("LICENSE", "vendor/x/LICENSE-MIT", "THIRD-PARTY-LICENSES.txt", "NOTICE", "vendor/x/COPYING"):
            self.assertEqual(found(path, f"Copyright 2020 A Person <{OUTSIDER}>"), [], path)
        self.assertEqual([rule for rule, _ in found("LICENSE", KEY_HEADER)], ["private-key"])

    def test_feedback_report_ids(self):
        for text in ("回報 " + "ABCD1234：", "（回報 " + "ABCDEFGH）", "as in report " + "ABCD1234",
                     "feedback " + "1A2B3C4D."):
            self.assertEqual([rule for rule, _ in found("docs/a.md", text)], ["feedback-report"], text)
        for text in ("回報 20261125", "report 20261125", "report SERVFAIL", "回報編號（8 碼，例如 `K7M2Q9XD`）",
                     "reports ABCD12345"):
            self.assertEqual(found("docs/a.md", text), [], text)

    def test_env_and_key_files_by_name(self):
        for path, rule in ((".env", "env-file"), ("app/.env.production", "env-file"), ("certs/server.pem", "key-file"),
                           ("home/.ssh/id_ed25519", "key-file"), ("a/b.p12", "key-file")):
            self.assertEqual([found_rule for found_rule, _ in found(path, "")], [rule], path)
        for path in ("src/env.ts", "id_ed25519.pub", "keys.rs"):
            self.assertEqual(found(path, ""), [], path)

    def test_references_to_excluded_paths(self):
        roots = ex.excluded_roots({"private": ["private/plan.md"], "tools/a/evidence": ["tools/a/evidence/run.json"],
                                   "NOTES.md": ["NOTES.md"], "docs/drafts": ["docs/drafts/vm.md"]})
        flagged = [("README.md", "See private/plan.md."), ("README.md", "[notes](NOTES.md)"),
                   ("docs/a.md", "[notes](../NOTES.md)"), ("docs/a.md", "見 `docs/drafts/vm.md`。"),
                   ("docs/a.md", "見 drafts/vm.md"), ("docs/a.md", "(../../docs/drafts)"),
                   ("tools/a/README.md", "Summary in `evidence/run.json`."),
                   ("tools/README.md", "a/evidence holds it"), ("src/x.py", 'ROOT / "private/plan.md"'),
                   ("Cargo.toml", 'exclude = ["private"]')]
        for path, text in flagged:
            self.assertEqual([rule for rule, _ in found(path, text, roots)], ["excluded-path"], (path, text))
        clean = [("README.md", "the privateer"), ("README.md", "/home/x/private/plan.md"),
                 ("docs/a.md", "NOTES.md is a file name"), ("tools/a/x.py", 'print({"evidence": 1})'),
                 ("src/x.ts", 'join(".claude/private/plan.md")'), ("docs/a.md", "docs/drafts.md"),
                 ("src/x.rs", '"private"')]
        for path, text in clean:
            self.assertEqual(found(path, text, roots), [], (path, text))

    def test_the_exclude_list_and_allowlist_only_answer_to_the_private_patterns(self):
        roots = ex.excluded_roots({"private": ["private/plan.md"]})
        for path in (ex.EXCLUDE_FILE, ex.ALLOW_FILE):
            self.assertEqual(found(path, f"/private/plan.md\n{KEY_HEADER}\n{OUTSIDER}\n", roots), [])
            self.assertEqual([rule for rule, _ in found(path, CODENAME, roots)], ["codename"])

    def test_binary_files_are_searched_for_the_private_patterns(self):
        data = b"\0\1binary " + CODENAME.encode() + b" /" + OUTSIDER.encode()
        self.assertEqual([rule for _, rule, _ in ex.scan_file("a.bin", data, rules(), {})], ["codename"])

    def test_the_allowlist_covers_only_its_path_and_pattern(self):
        allowances = ex.Allowances("# x\nsrc/fixtures/*\t^-----BEGIN\tfake keys in tests\nunused.rs\tnothing\tunused\n")
        files = {"src/fixtures/a.rs": KEY_HEADER.encode(), "src/main.rs": KEY_HEADER.encode()}
        problems = ex.scan(files, rules(), {}, allowances)
        self.assertEqual(len(problems), 1)
        self.assertTrue(problems[0].startswith("src/main.rs:1: private-key: -----BEGIN OPE"), problems)
        self.assertNotIn("PRIVATE KEY", problems[0])
        self.assertEqual(allowances.unused(), [3])
        with self.assertRaises(ex.Failure):
            ex.Allowances("src/a.rs\tno reason\n")


class ForeignList(unittest.TestCase):
    def test_full_shas_with_a_date_and_a_reason(self):
        listed = ex.ForeignCommits(f"# approved\n\n{'a' * 40}\t2026-12-03\tpull request #4\n"
                                   f"{'b' * 40}\t2026-12-04\tpull request #5\n")
        self.assertEqual(sorted(listed.reasons), ["a" * 40, "b" * 40])
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertTrue(listed.approves("a" * 40))
            self.assertTrue(listed.approves("a" * 40))
            self.assertFalse(listed.approves("c" * 40))
        self.assertEqual(said.getvalue().count("approved in"), 1)
        self.assertEqual(ex.ForeignCommits("# none yet\n").reasons, {})

    def test_anything_looser_is_refused(self):
        for line in ("a" * 12 + "\t2026-12-03\tshort", "A" * 40 + "\t2026-12-03\tupper case",
                     "a" * 40 + "\t2026-13-03\tno such month", "a" * 40 + "\t2026-12-3\tloose date",
                     "a" * 40 + "\t2026-12-03", "a" * 40 + "\t2026-12-03\t ", "a" * 40 + " 2026-12-03 spaces",
                     "a" * 40 + "\t2026-12-03\tx\textra", f"{'a' * 40}\t2026-12-03\tonce\n{'a' * 40}\t2026-12-04\ttwice"):
            with self.assertRaises(ex.Failure, msg=line):
                ex.ForeignCommits(line + "\n")

    def test_a_checkout_without_a_list_approves_nothing(self):
        folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, folder)
        self.assertEqual(ex.ForeignCommits.of(folder).reasons, {})


class Repos(unittest.TestCase):
    """A private repository with private and public files, and a place for the public one."""

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.private = self.folder / "private"
        self.public = self.folder / "public"
        self.private.mkdir()
        git(self.private, "init", "-q")
        self.write(FILES)
        (self.private / "run.sh").write_text("#!/bin/sh\necho hi\n")
        (self.private / "run.sh").chmod(0o755)
        self.commit("Private work\n\nCo-Authored-By: Someone <someone@example.com>\n")

    def write(self, files):
        for path, text in files.items():
            target = self.private / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)

    def commit(self, message="More work"):
        git(self.private, "add", "-A")
        git(self.private, "commit", "-q", "-F", "-", data=message)
        return git(self.private, "rev-parse", "HEAD")

    def run_helper(self, command, *arguments, env=None):
        environment = {key: value for key, value in os.environ.items()
                       if not key.startswith(("GIT_", "CM_EXPORT_TEST_", ex.DENY_ENV))}
        environment.update(env or {})
        extra = [] if command == "check" else ["--public", str(self.public)]
        return subprocess.run([sys.executable, "-I", str(HELPER), command, "--private", str(self.private), *extra,
                               *arguments], capture_output=True, text=True, env=environment)

    def export(self, *arguments, env=None):
        result = self.run_helper("export", *arguments, env=env)
        if result.returncode == 0:
            self.assertRegex(result.stdout, r"^[0-9a-f]{40}\n$")
        return result

    def approve(self, *shas):
        """Lists <shas> in the private checkout's public-foreign-commits.txt (left uncommitted)."""
        self.write({ex.FOREIGN_FILE: "".join(f"{sha}\t2026-12-03\tmerged pull request\n" for sha in shas)})

    def public_log(self, ref="HEAD"):
        return git(self.public, "log", "--format=%H|%an|%ae|%cn|%ce|%B%x00", ref).split("\0")

    def private_deny(self, text):
        """Puts the deny list in its private home, the git common dir's info/."""
        path = self.private / ".git" / "info" / ex.DENY_NAME
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)
        return path


class Export(Repos):
    def test_the_public_tree_becomes_one_zoefix_commit(self):
        result = self.export()
        self.assertEqual(result.returncode, 0, result.stderr)
        sha = result.stdout.strip()
        self.assertEqual(git(self.public, "rev-parse", "HEAD"), sha)
        self.assertEqual(git(self.public, "remote", "get-url", "origin"), ex.REMOTE)
        self.assertEqual(git(self.public, "config", "user.name"), ex.IDENTITY_NAME)
        self.assertEqual(git(self.public, "config", "user.email"), ex.IDENTITY_EMAIL)
        self.assertEqual(git(self.public, "rev-list", "--count", "HEAD"), "1")
        line = git(self.public, "log", "-1", "--format=%an|%ae|%cn|%ce|%ad|%cd", "--date=format:%z")
        self.assertEqual(line, f"zoefix|{ex.IDENTITY_EMAIL}|zoefix|{ex.IDENTITY_EMAIL}|+0000|+0000")
        headers, message = git(self.public, "cat-file", "commit", "HEAD").split("\n\n", 1)
        self.assertEqual([line.split()[0] for line in headers.splitlines()], ["tree", "author", "committer"])
        self.assertEqual(message, "Claude Manager 0.9.1")
        self.assertEqual(set(git(self.public, "ls-files").splitlines()), PUBLISHED)
        self.assertIn("100755", git(self.public, "ls-files", "-s", "run.sh"))
        self.assertEqual((self.public / "src/lib.rs").read_text(), FILES["src/lib.rs"])
        for private in ("NOTES.md", "private", "tools/a/evidence", ex.DENY_FILE):
            self.assertFalse((self.public / private).exists(), private)
        self.assertIn("files to publish", result.stderr)

    def test_an_unchanged_tree_is_refused(self):
        first = self.export().stdout.strip()
        git(self.private, "commit", "-q", "--allow-empty", "-m", "Nothing public")
        again = self.export()
        self.assertEqual(again.returncode, 1)
        self.assertIn("nothing changed", again.stderr)
        self.assertEqual(git(self.public, "rev-parse", "HEAD"), first)
        self.assertEqual(git(self.public, "status", "--porcelain"), "")

    def test_a_later_revision_adds_one_commit_with_the_message_given(self):
        first = self.export().stdout.strip()
        self.write({"src/lib.rs": "pub fn answer() -> u32 {\n    43\n}\n", "private/plan.md": "changed\n"})
        git(self.private, "rm", "-q", "tools/a/tool.py")
        self.commit()
        result = self.export("--message", "Claude Manager 0.9.1 (fix)")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.public, "rev-parse", "HEAD^"), first)
        self.assertEqual(git(self.public, "log", "-1", "--format=%B"), "Claude Manager 0.9.1 (fix)")
        self.assertEqual(set(git(self.public, "ls-files").splitlines()), PUBLISHED - {"tools/a/tool.py"})
        self.assertFalse((self.public / "tools/a").exists())

    def test_an_older_revision_can_be_exported(self):
        old = git(self.private, "rev-parse", "HEAD")
        self.write({"README.md": "# App 2\n"})
        self.commit()
        result = self.export("--rev", old[:10])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.public / "README.md").read_text(), FILES["README.md"])

    def test_messages_with_trailers_are_refused(self):
        for message in ("Claude Manager 0.9.1\n\nCo-Authored-By: A <a@example.com>", "Release\n\nSigned-off-by: x",
                        "Claude Manager\n\nReviewed-by: someone"):
            result = self.export("--message", message)
            self.assertEqual(result.returncode, 1, message)
            self.assertIn("trailer", result.stderr)
        self.assertFalse(self.public.exists())

    def test_a_leak_stops_the_export_before_the_public_repository_exists(self):
        for leak in (KEY_HEADER, f"name: {CODENAME}", f"mail {OUTSIDER}", "see private/plan.md"):
            self.write({"src/leak.rs": f"// {leak}\n"})
            self.commit()
            result = self.export()
            self.assertEqual(result.returncode, 1, leak)
            self.assertIn("src/leak.rs:1:", result.stderr)
            self.assertNotIn(KEY_HEADER, result.stderr)
            self.assertFalse(self.public.exists())

    def test_the_allowlist_lets_a_fixture_through(self):
        self.write({"src/leak.rs": f"// {KEY_HEADER}\n",
                    "scripts/release/public-allow.txt": "src/leak.rs\t^-----BEGIN OPENSSH\ta test key header\n"})
        self.commit()
        self.assertEqual(self.export().returncode, 0)

    def test_the_deny_list_must_itself_stay_private(self):
        self.write({"scripts/release/public-exclude.txt": "/NOTES.md\n"})
        self.commit()
        result = self.export()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"must exclude {ex.DENY_FILE}", result.stderr)

    def test_links_in_the_tree_are_refused(self):
        os.symlink("src/lib.rs", self.private / "link.rs")
        self.commit()
        result = self.export()
        self.assertEqual(result.returncode, 1)
        self.assertIn("link.rs is a link", result.stderr)

    def test_uncommitted_public_changes_and_odd_settings_are_refused(self):
        self.export()
        self.write({"README.md": "# App 2\n"})
        self.commit()
        (self.public / "scratch.txt").write_text("mine")
        result = self.export()
        self.assertEqual(result.returncode, 1)
        self.assertIn("uncommitted changes", result.stderr)
        (self.public / "scratch.txt").unlink()
        git(self.public, "config", "url.https://elsewhere.example/.insteadOf", "https://github.com/")
        result = self.export()
        self.assertEqual(result.returncode, 1)
        self.assertIn("url.https://elsewhere.example/.insteadof", result.stderr)
        git(self.public, "config", "--unset", "url.https://elsewhere.example/.insteadOf")
        git(self.public, "remote", "set-url", "origin", "https://github.com/someone/claude-manager.git")
        result = self.export()
        self.assertEqual(result.returncode, 1)
        self.assertIn("origin is https://github.com/someone/claude-manager.git", result.stderr)

    def test_check_changes_nothing(self):
        result = self.run_helper("check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("NOTES.md (1 files)", result.stderr)
        self.assertFalse(self.public.exists())

    def test_a_malformed_foreign_list_stops_check_and_export(self):
        self.write({ex.FOREIGN_FILE: "0565af0\t2026-12-03\tshort SHA\n"})
        for command in ("check", "export"):
            result = self.run_helper(command)
            self.assertEqual(result.returncode, 1, command)
            self.assertIn(f"{ex.FOREIGN_FILE}:1: '0565af0' is not a full lowercase commit SHA", result.stderr)
        self.assertFalse(self.public.exists())


class DenyLocation(Repos):
    """The deny list moves out of version control; until it has, the tracked copy still counts."""

    def test_the_private_copy_wins_over_the_tracked_one(self):
        self.private_deny("other\tgrey-owl\n")
        self.write({"src/leak.rs": f"// {CODENAME}\n"})
        self.commit()
        self.assertEqual(self.run_helper("check").returncode, 0)
        self.write({"src/leak.rs": "// grey-owl\n"})
        self.commit()
        result = self.run_helper("check")
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/leak.rs:1: other: grey-owl", result.stderr)

    def test_the_tracked_copy_counts_until_it_moves(self):
        result = self.run_helper("check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"read from the tracked {ex.DENY_FILE}; move it to", result.stderr)
        git(self.private, "rm", "-q", ex.DENY_FILE)
        self.commit()
        result = self.run_helper("check")
        self.assertEqual(result.returncode, 1)
        self.assertIn("private deny list", result.stderr)
        self.assertIn("is missing", result.stderr)
        self.private_deny(f"codename\t{CODENAME}\n")
        result = self.run_helper("check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("tracked", result.stderr)
        self.write({"src/leak.rs": f"// {CODENAME}\n"})
        self.commit()
        self.assertIn("src/leak.rs:1: codename", self.export().stderr)
        self.assertFalse(self.public.exists())

    def test_the_environment_names_another_place_and_then_only_that_counts(self):
        elsewhere = self.folder / "deny.txt"
        result = self.run_helper("check", env={ex.DENY_ENV: str(elsewhere)})
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"the private deny list {elsewhere} is missing", result.stderr)
        elsewhere.write_text("other\tgrey-owl\n")
        self.write({"src/leak.rs": "// grey-owl\n"})
        self.commit()
        result = self.run_helper("check", env={ex.DENY_ENV: str(elsewhere)})
        self.assertIn("src/leak.rs:1: other: grey-owl", result.stderr)
        self.assertIn("must be an absolute path", self.run_helper("check", env={ex.DENY_ENV: "deny.txt"}).stderr)

    def test_push_reads_the_private_copy(self):
        self.assertEqual(self.export().returncode, 0)
        remote = self.folder / "remote.git"
        git(self.folder, "init", "-q", "--bare", str(remote))
        git(self.public, "remote", "set-url", "origin", str(remote))
        env = {ex.TEST_REMOTE: str(remote), ex.TEST_LOGIN: ex.IDENTITY_NAME}
        (self.private / ex.DENY_FILE).unlink()
        result = self.run_helper("push", env=env)
        self.assertEqual(result.returncode, 1)
        self.assertIn("is missing", result.stderr)
        self.private_deny(f"codename\t{CODENAME}\n")
        result = self.run_helper("push", env=env)
        self.assertEqual(result.returncode, 0, result.stderr)


class Push(Repos):
    def setUp(self):
        super().setUp()
        self.assertEqual(self.export().returncode, 0)
        self.remote = self.folder / "remote.git"
        git(self.folder, "init", "-q", "--bare", str(self.remote))
        git(self.public, "remote", "set-url", "origin", str(self.remote))
        self.env = {ex.TEST_REMOTE: str(self.remote), ex.TEST_LOGIN: ex.IDENTITY_NAME}

    def push(self, env=None):
        return self.run_helper("push", env=dict(self.env, **(env or {})))

    def remote_main(self):
        return git(self.remote, "rev-parse", "--verify", "--quiet", "refs/heads/main", check=False)

    def test_pushes_main_to_a_local_bare_repository(self):
        head = git(self.public, "rev-parse", "HEAD")
        result = self.push()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, head + "\n")
        self.assertEqual(self.remote_main(), head)
        self.assertIn(f"--commit {head}", result.stderr)
        again = self.push()
        self.assertEqual((again.returncode, again.stdout), (0, head + "\n"))
        self.assertIn("already has", again.stderr)
        self.write({"README.md": "# App 2\n"})
        self.commit()
        self.assertEqual(self.export(env={ex.TEST_REMOTE: str(self.remote)}).returncode, 0)
        newer = git(self.public, "rev-parse", "HEAD")
        self.assertEqual(self.push().returncode, 0)
        self.assertEqual(self.remote_main(), newer)

    def test_gh_must_be_signed_in_as_zoefix(self):
        result = self.push({ex.TEST_LOGIN: "someone-else"})
        self.assertEqual(result.returncode, 1)
        self.assertIn("gh is signed in as someone-else, not zoefix", result.stderr)
        self.assertEqual(self.remote_main(), "")

    def test_the_test_hooks_only_work_with_a_local_bare_repository(self):
        result = self.run_helper("push", env={ex.TEST_LOGIN: ex.IDENTITY_NAME})
        self.assertEqual(result.returncode, 1)
        self.assertIn("only applies together with", result.stderr)
        for remote in ("https://example.com/x.git", "remote.git", str(self.folder / "nowhere"), str(self.public)):
            result = self.push({ex.TEST_REMOTE: remote})
            self.assertEqual(result.returncode, 1, remote)
            self.assertIn("absolute path of a local bare repository", result.stderr)
        self.assertEqual(self.remote_main(), "")

    def test_without_test_hooks_gh_is_asked_and_origin_must_be_github(self):
        gh = self.folder / "bin" / "gh"
        gh.parent.mkdir()
        environment = {key: value for key, value in os.environ.items()
                       if not key.startswith(("GIT_", "CM_EXPORT_TEST_"))}
        for login, expected in (("someone-else", "gh is signed in as someone-else"),
                                ("zoefix", f"origin is {self.remote}, not {ex.REMOTE}")):
            gh.write_text(f"#!/bin/sh\n[ \"$*\" = 'api user --jq .login' ] && [ \"$GH_HOST\" = github.com ] "
                          f"&& [ -z \"$GH_REPO\" ] && echo {login}\n")
            gh.chmod(0o755)
            result = subprocess.run([sys.executable, "-I", str(HELPER), "push", "--private", str(self.private),
                                     "--public", str(self.public), "--gh", str(gh)], capture_output=True,
                                    text=True, env=dict(environment, GH_REPO="someone/else"))
            self.assertEqual(result.returncode, 1)
            self.assertIn(expected, result.stderr)
        result = self.run_helper("push", "--gh", "gh")
        self.assertIn("gh must be an absolute path", result.stderr)
        self.assertEqual(self.remote_main(), "")

    def test_commits_by_anyone_else_are_refused(self):
        others = [dict(ZOEFIX, GIT_AUTHOR_NAME="Someone", GIT_AUTHOR_EMAIL="someone@example.com"),
                  dict(ZOEFIX, GIT_COMMITTER_EMAIL=f"1+zoefix{AT}users.noreply.github.com")]
        for env in others:
            git(self.public, "commit", "-q", "--allow-empty", "-m", "Claude Manager 0.9.2", env=env)
            result = self.push()
            self.assertEqual(result.returncode, 1)
            self.assertIn(f"only zoefix <{ex.IDENTITY_EMAIL}> may appear", result.stderr)
            git(self.public, "reset", "-q", "--hard", "HEAD^")
        self.assertEqual(self.remote_main(), "")

    def test_trailers_are_refused(self):
        for message in ("Claude Manager 0.9.2\n\nSigned-off-by: zoefix <x@example.com>\n",
                        "Claude Manager 0.9.2\n\nRelease-note: faster\n"):
            git(self.public, "commit", "-q", "--allow-empty", "-F", "-", env=ZOEFIX, data=message)
            result = self.push()
            self.assertEqual(result.returncode, 1, message)
            self.assertIn("trailer lines", result.stderr)
            git(self.public, "reset", "-q", "--hard", "HEAD^")

    def test_a_remote_main_that_is_not_our_ancestor_is_refused(self):
        other = self.folder / "other"
        git(self.folder, "init", "-q", str(other))
        git(other, "commit", "-q", "--allow-empty", "-m", "Claude Manager 0.0.1", env=ZOEFIX)
        git(other, "push", "-q", str(self.remote), "main")
        theirs = self.remote_main()
        result = self.push()
        self.assertEqual(result.returncode, 1)
        self.assertIn("is not an ancestor of ours", result.stderr)
        self.assertEqual(self.remote_main(), theirs)

    def test_a_remote_main_by_someone_else_is_refused(self):
        self.assertEqual(self.push().returncode, 0)
        clone = self.folder / "clone"
        git(self.folder, "clone", "-q", str(self.remote), str(clone))
        git(clone, "commit", "-q", "--allow-empty", "-m", "Drive-by")
        git(clone, "push", "-q", "origin", "main")
        theirs = self.remote_main()
        git(self.public, "commit", "-q", "--allow-empty", "-m", "Claude Manager 0.9.2", env=ZOEFIX)
        result = self.push()
        self.assertEqual(result.returncode, 1)
        self.assertIn("the remote main has", result.stderr)
        self.assertEqual(self.remote_main(), theirs)

    def merge_on_github(self, text="# App, as merged\n"):
        """A pull request merged into the remote main, then fetched and fast-forwarded into the
        public main, as after an owner-approved merge on GitHub. Returns its SHA."""
        clone = self.folder / "contributor"
        git(self.folder, "clone", "-q", str(self.remote), str(clone))
        (clone / "README.md").write_text(text)
        git(clone, "commit", "-q", "-am", "feat: a contribution (#4)", env=MERGED)
        git(clone, "push", "-q", "origin", "main")
        merged = git(clone, "rev-parse", "HEAD")
        git(self.public, "fetch", "-q", str(self.remote), "main")
        git(self.public, "merge", "-q", "--ff-only", "FETCH_HEAD")
        self.assertEqual(git(self.public, "rev-parse", "HEAD"), merged)
        return merged

    def test_an_approved_foreign_commit_is_built_on_and_pushed_over(self):
        self.assertEqual(self.push().returncode, 0)
        merged = self.merge_on_github()
        self.write({"src/lib.rs": "pub fn answer() -> u32 {\n    43\n}\n"})
        self.commit()
        refused = self.export(env={ex.TEST_REMOTE: str(self.remote)})
        self.assertEqual(refused.returncode, 1)
        self.assertIn(f"{merged[:12]} by Contributor <contributor@example.com>, GitHub <noreply@example.com>",
                      refused.stderr)
        self.assertEqual(git(self.public, "rev-parse", "HEAD"), merged)
        self.approve(merged)
        result = self.export(env={ex.TEST_REMOTE: str(self.remote)})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"{merged[:12]} is not zoefix's own; approved in {ex.FOREIGN_FILE}", result.stderr)
        new = result.stdout.strip()
        self.assertEqual(git(self.public, "rev-parse", "HEAD^"), merged)
        pushed = self.push()
        self.assertEqual(pushed.returncode, 0, pushed.stderr)
        self.assertEqual(self.remote_main(), new)
        self.assertEqual(git(self.remote, "rev-list", "--count", "main"), "3")

    def test_an_unlisted_foreign_commit_is_refused(self):
        self.assertEqual(self.push().returncode, 0)
        merged = self.merge_on_github()
        self.approve("0" * 40)
        git(self.public, "commit", "-q", "--allow-empty", "-m", "Claude Manager 0.9.2", env=ZOEFIX)
        for result in (self.push(), self.export(env={ex.TEST_REMOTE: str(self.remote)})):
            self.assertEqual(result.returncode, 1)
            self.assertIn(f"has {merged[:12]} by Contributor", result.stderr)
        self.assertEqual(self.remote_main(), merged)

    def test_a_listed_sha_does_not_cover_other_content_with_the_same_metadata(self):
        self.assertEqual(self.push().returncode, 0)
        before = self.remote_main()
        merged = self.merge_on_github()
        git(self.remote, "update-ref", "refs/heads/main", before)
        git(self.public, "reset", "-q", "--hard", before)
        (self.public / "README.md").write_text("# App, as merged\nand something else\n")
        git(self.public, "commit", "-q", "-am", "feat: a contribution (#4)", env=MERGED)
        other = git(self.public, "rev-parse", "HEAD")
        self.assertNotEqual(other, merged)
        self.assertEqual(git(self.public, "log", "-1", "--format=%an %ae %cn %ce %ad %cd %B", other),
                         git(self.public, "log", "-1", "--format=%an %ae %cn %ce %ad %cd %B", merged))
        self.approve(merged)
        git(self.public, "commit", "-q", "--allow-empty", "-m", "Claude Manager 0.9.2", env=ZOEFIX)
        result = self.push()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"has {other[:12]} by Contributor", result.stderr)
        self.assertEqual(self.remote_main(), before)

    def test_an_approved_commit_the_remote_lacks_has_its_tree_scanned(self):
        self.assertEqual(self.push().returncode, 0)
        before = self.remote_main()
        (self.public / "src/leak.rs").write_text(f"// {CODENAME}\n")
        git(self.public, "add", "src/leak.rs")
        git(self.public, "commit", "-q", "-m", "feat: a contribution (#4)", env=MERGED)
        merged = git(self.public, "rev-parse", "HEAD")
        git(self.public, "rm", "-q", "src/leak.rs")
        git(self.public, "commit", "-q", "-m", "Claude Manager 0.9.2", env=ZOEFIX)
        self.approve(merged)
        result = self.push()
        self.assertEqual(result.returncode, 1)
        self.assertIn("src/leak.rs:1: codename", result.stderr)
        self.assertIn(f"in the public main at {merged[:12]}", result.stderr)
        self.assertEqual(self.remote_main(), before)

    def test_the_public_main_is_checked_again_before_it_leaves(self):
        for path, text, expected in (("src/leak.rs", f"// {CODENAME}\n", "src/leak.rs:1: codename"),
                                     ("NOTES.md", "notes\n", "holds private paths: NOTES.md")):
            (self.public / path).write_text(text)
            git(self.public, "add", path)
            git(self.public, "commit", "-q", "-m", "Claude Manager 0.9.2", env=ZOEFIX)
            result = self.push()
            self.assertEqual(result.returncode, 1, path)
            self.assertIn(expected, result.stderr)
            git(self.public, "reset", "-q", "--hard", "HEAD^")
        self.assertEqual(self.remote_main(), "")


class CommandLine(unittest.TestCase):
    def test_usage_and_test_hook_misuse(self):
        result = subprocess.run(["bash", str(SCRIPT)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn("Usage: scripts/release/export-public.sh", result.stdout)
        folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, folder)
        environment = {key: value for key, value in os.environ.items() if not key.startswith("CM_EXPORT_TEST_")}
        environment.update({ex.TEST_LOGIN: "zoefix", "CM_PUBLIC_REPO": str(Path(folder) / "public")})
        result = subprocess.run(["bash", str(SCRIPT), "push"], capture_output=True, text=True, env=environment)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stderr, "export-public.sh: CM_EXPORT_TEST_GH_LOGIN only applies together with "
                                        "CM_EXPORT_TEST_REMOTE\n")


if __name__ == "__main__":
    unittest.main()
