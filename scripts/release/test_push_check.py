"""Offline tests of check-push: `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`.

A local bare repository stands in for GitHub; nothing here talks to the network.
"""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import export_public as ex  # noqa: E402
import push_check  # noqa: E402
import test_export_public as base  # noqa: E402

CHECK = Path(__file__).resolve().parent / "push_check.py"
ZOEFIX = base.ZOEFIX
CONTRIBUTOR = "12345+contributor" + base.AT + "users.noreply.github.com"
OTHER = {"GIT_AUTHOR_NAME": "Contributor", "GIT_AUTHOR_EMAIL": CONTRIBUTOR,
         "GIT_COMMITTER_NAME": "Contributor", "GIT_COMMITTER_EMAIL": CONTRIBUTOR}
CLAUDE = "Co-Authored-By: Claude Opus 5.5 <noreply" + base.AT + "anthropic.com>"
ALLOW = f"src/fixture.rs\t^{base.KEY_HEADER}$\ta test key header\n"
PUBLIC = {"README.md": "# App\n", "src/lib.rs": "pub fn answer() -> u32 {\n    42\n}\n",
          "scripts/release/public-exclude.txt": base.EXCLUDES, "scripts/release/public-allow.txt": ALLOW}
DENY = f"codename\t{base.CODENAME}\n"


def clean_env(extra=None):
    environment = {key: value for key, value in os.environ.items()
                   if not key.startswith(("GIT_", "CM_EXPORT_TEST_", ex.DENY_ENV))}
    environment.update({"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"})
    environment.update(extra or {})
    return environment


class Remote(unittest.TestCase):
    """A bare repository standing in for GitHub with one public commit, and a clone to work in."""

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.remote = self.folder / "github.git"
        base.git(self.folder, "init", "-q", "--bare", str(self.remote))
        seed = self.folder / "seed"
        base.git(self.folder, "init", "-q", str(seed))
        self.write(PUBLIC, seed)
        base.git(seed, "add", "-A")
        base.git(seed, "commit", "-q", "-m", "Claude Manager 0.9.1", env=ZOEFIX)
        base.git(seed, "push", "-q", str(self.remote), "main")
        self.work = self.folder / "work"
        base.git(self.folder, "clone", "-q", str(self.remote), str(self.work))
        self.deny = Path(base.git(self.work, "rev-parse", "--path-format=absolute", "--git-common-dir"),
                         "info", ex.DENY_NAME)
        self.deny.parent.mkdir(exist_ok=True)
        self.deny.write_text(DENY)

    def write(self, files, folder=None):
        for path, text in files.items():
            target = (folder or self.work) / path
            target.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(text, bytes):
                target.write_bytes(text)
            else:
                target.write_text(text)

    def commit(self, message="Add a feature", files=None, env=None, folder=None):
        folder = folder or self.work
        if files:
            self.write(files, folder)
        base.git(folder, "add", "-A")
        base.git(folder, "commit", "-q", "--allow-empty", "-F", "-", data=message, env=env or ZOEFIX)
        return base.git(folder, "rev-parse", "HEAD")

    def remote_main(self):
        return base.git(self.remote, "rev-parse", "refs/heads/main")

    def check(self, *updates, remote="origin", url=None, env=None, repo=None):
        """Runs the check as the hook does, by default for pushing HEAD to main."""
        updates = updates or (("refs/heads/main", base.git(self.work, "rev-parse", "HEAD"), "refs/heads/main",
                               self.remote_main()),)
        lines = "".join(" ".join(update) + "\n" for update in updates)
        return subprocess.run([sys.executable, "-I", "-B", str(CHECK), "--repo", str(repo or self.work), remote,
                               url or str(self.remote)], input=lines, capture_output=True, text=True,
                              env=clean_env(env))

    def refused(self, result, *expected):
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("nothing is pushed", result.stderr)
        for text in expected:
            self.assertIn(text, result.stderr)

    def passed(self, result, commits):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"check-push: {commits} new commit(s) for origin pass the checks", result.stderr)


class Content(Remote):
    def test_clean_commits_by_zoefix_pass(self):
        self.commit("Add a feature\n\n" + CLAUDE + "\n", {"src/new.rs": "// mail dev@example.com\n"})
        self.commit("Fix it", {"src/new.rs": f"// {ex.IDENTITY_EMAIL}\n"})
        self.passed(self.check(), 2)

    def test_each_kind_of_leak_names_the_commit_and_line(self):
        cases = [(f"// {base.KEY_HEADER}\n", "private-key"), (f"let t = \"{base.TOKEN}\";\n", "github-token"),
                 (f"// ask {base.OUTSIDER}\n", f"email: {base.OUTSIDER}"),
                 ("// 回報 " + "ABCD1234\n", "feedback-report"), (f"// {base.CODENAME}\n", "codename")]
        for text, expected in cases:
            sha = self.commit(files={"src/leak.rs": "fn a() {}\n" + text})
            result = self.check()
            self.refused(result, f"{sha[:12]} src/leak.rs:2: {expected}")
            self.assertNotIn(base.TOKEN, result.stderr)
            self.assertNotIn("PRIVATE KEY", result.stderr)
            base.git(self.work, "reset", "-q", "--hard", "HEAD^")

    def test_only_what_a_commit_adds_counts(self):
        """A line already on GitHub is not the push's doing; a moved or kept line adds nothing."""
        seed = self.folder / "seed"
        self.commit("feat: contribution", {"src/old.rs": f"// {base.OUTSIDER}\nfn a() {{}}\n"}, env=OTHER, folder=seed)
        base.git(seed, "push", "-q", str(self.remote), "main")
        base.git(self.work, "pull", "-q", "--ff-only")
        self.commit(files={"src/old.rs": f"fn a() {{}}\n// {base.OUTSIDER}\nfn b() {{}}\n"})
        self.passed(self.check(), 1)

    def test_the_allowlist_of_the_pushed_tip_applies(self):
        self.commit(files={"src/fixture.rs": f"// {base.KEY_HEADER}\n", "src/other.rs": f"// {base.KEY_HEADER}\n"})
        self.refused(self.check(), "src/other.rs:1: private-key")
        base.git(self.work, "rm", "-q", "src/other.rs")
        base.git(self.work, "commit", "-q", "--amend", "--no-edit", env=ZOEFIX)
        self.passed(self.check(), 1)

    def test_private_paths_are_refused_whatever_the_change(self):
        for files in ({"NOTES.md": "notes\n"}, {"private/plan.md": "plan\n"}, {ex.DENY_FILE: DENY},
                      {"tools/a/evidence/run.json": "{}\n"}, {"src/__pycache__/x.pyc": b"\0"}):
            path = next(iter(files))
            sha = self.commit(files=files)
            root = ex.Excludes(base.EXCLUDES).root(path)
            self.refused(self.check(), f"{sha[:12]} {path}: private-path: {ex.EXCLUDE_FILE} keeps {root} private")
            base.git(self.work, "reset", "-q", "--hard", "HEAD^")

    def test_binary_files_and_key_files(self):
        sha = self.commit(files={"assets/a.bin": b"\0\1" + base.CODENAME.encode() + b"\0"})
        self.refused(self.check(), f"{sha[:12]} assets/a.bin:1: codename")
        base.git(self.work, "reset", "-q", "--hard", "HEAD^")
        sha = self.commit(files={"certs/server.pem": "x\n", ".env.production": "A=1\n"})
        self.refused(self.check(), f"{sha[:12]} certs/server.pem: key-file", f"{sha[:12]} .env.production: env-file")

    def test_a_merge_answers_for_its_own_resolution_only(self):
        start = base.git(self.work, "rev-parse", "HEAD")
        base.git(self.work, "switch", "-q", "-c", "side")
        self.commit("Side", {"src/lib.rs": "pub fn answer() -> u32 {\n    41\n}\n"})
        base.git(self.work, "switch", "-q", "main")
        self.commit("Main", {"src/lib.rs": "pub fn answer() -> u32 {\n    43\n}\n"})
        base.git(self.work, "merge", "-q", "side", check=False, env=ZOEFIX)
        self.write({"src/lib.rs": f"// {base.CODENAME}\npub fn answer() -> u32 {{\n    44\n}}\n"})
        merge = self.commit("Merge side")
        self.assertEqual(len(base.git(self.work, "log", "-1", "--format=%P").split()), 2)
        result = self.check()
        self.refused(result, f"{merge[:12]} src/lib.rs:1: codename", "in the 3 commit(s)")
        base.git(self.work, "reset", "-q", "--hard", start)
        base.git(self.work, "switch", "-q", "side")
        self.commit("Side 2", {"src/side.rs": "fn side() {}\n"})
        base.git(self.work, "switch", "-q", "main")
        self.commit("Main 2", {"src/main2.rs": "fn main2() {}\n"})
        base.git(self.work, "merge", "-q", "--no-edit", "side", env=ZOEFIX)
        self.passed(self.check(), 4)

    def test_a_tip_without_the_exclude_list_is_refused(self):
        base.git(self.work, "rm", "-q", ex.EXCLUDE_FILE)
        self.commit()
        result = self.check()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"has no {ex.EXCLUDE_FILE}", result.stderr)


class People(Remote):
    def test_author_and_committer_must_be_zoefix(self):
        for env, role in ((dict(ZOEFIX, GIT_AUTHOR_NAME="Zoe"), "author: Zoe"),
                          (dict(ZOEFIX, GIT_COMMITTER_EMAIL="dev@example.com"), "committer: zoefix <dev@example.com>")):
            sha = self.commit(env=env)
            self.refused(self.check(), f"{sha[:12]} {role}")
            base.git(self.work, "reset", "-q", "--hard", "HEAD^")

    def test_a_listed_foreign_commit_may_be_someone_else_but_is_still_scanned(self):
        sha = self.commit(f"feat: contribution\n\nSigned-off-by: Contributor <{CONTRIBUTOR}>\n"
                          f"Reviewed-by: Someone <{base.OUTSIDER}>\n", {"src/c.rs": "fn c() {}\n"}, env=OTHER)
        self.refused(self.check(), f"{sha[:12]} author: Contributor")
        self.write({ex.FOREIGN_FILE: f"{sha}\t2026-12-09\tpull request #20\n"})
        result = self.check()
        self.refused(result, f"{sha[:12]} message:4: email: {base.OUTSIDER}")
        self.assertNotIn("author: Contributor", result.stderr)
        self.assertIn(f"{sha[:12]} is not zoefix's own; approved in {ex.FOREIGN_FILE}", result.stderr)

    def test_commits_any_remote_ref_has_are_not_checked_again(self):
        side = self.folder / "contributor"
        base.git(self.folder, "clone", "-q", str(self.remote), str(side))
        contributed = self.commit("feat: contribution", {"src/c.rs": "fn c() {}\n"}, env=OTHER, folder=side)
        base.git(side, "push", "-q", "origin", "HEAD:refs/pull/7/head")
        base.git(self.work, "fetch", "-q", "origin", "refs/pull/7/head")
        base.git(self.work, "merge", "-q", "--ff-only", "FETCH_HEAD")
        self.commit("Build on the contribution")
        self.passed(self.check(), 1)
        self.assertEqual(base.git(self.work, "rev-parse", "HEAD^"), contributed)
        result = self.check(url=str(self.folder / "nowhere.git"))
        self.refused(result, f"{contributed[:12]} author: Contributor", "could not list the refs of origin")


class Messages(Remote):
    def test_addresses_urls_and_secrets_in_messages(self):
        cases = [(f"Fix\n\nAsked by {base.OUTSIDER}", f"message:3: email: {base.OUTSIDER}"),
                 ("Fix\n\nSee http://10.1.2.3:8080/x", "message:3: internal-url: http://10.1.2.3"),
                 ("Fix\n\nPush to git" + base.AT + "192.168.50.2:team/app.git", "message:3: internal-url: git"),
                 ("Fix\n\nhttps://git.corp/team/app", "message:3: internal-url: https://git.corp"),
                 ("Fix\n\nThe box at 172.20.0.4:22", "message:3: internal-url: 172.20.0.4:22"),
                 (f"Fix\n\ntoken {base.TOKEN}", "message:3: github-token: ghp_"),
                 (f"Fix the {base.CODENAME} build", "message:1: codename"),
                 ("Fix\n\n回報 " + "ABCD1234", "message:3: feedback-report")]
        for message, expected in cases:
            sha = self.commit(message)
            result = self.check()
            self.refused(result, f"{sha[:12]} {expected}")
            self.assertNotIn(base.TOKEN, result.stderr)
            base.git(self.work, "reset", "-q", "--hard", "HEAD^")

    def test_what_messages_may_hold(self):
        self.commit("Fix\n\nTry http://localhost:1420 or http://127.0.0.1:8080, version 10.0.1.2;\n"
                    "https://github.com/zoefix/claude-manager/pull/3, dev@example.com, "
                    f"{ex.IDENTITY_EMAIL}\n\n{CLAUDE}\n")
        self.passed(self.check(), 1)

    def test_annotated_tags_are_checked_like_commits(self):
        self.commit()
        base.git(self.work, "tag", "-a", "v1", "-m", "Version 1", env=ZOEFIX)
        tag = base.git(self.work, "rev-parse", "v1")
        update = ("refs/tags/v1", tag, "refs/tags/v1", "0" * 40)
        self.passed(self.check(update), 1)
        base.git(self.work, "tag", "-a", "v2", "-m", f"Ask {base.OUTSIDER}", env=OTHER)
        tag = base.git(self.work, "rev-parse", "v2")
        self.refused(self.check(("refs/tags/v2", tag, "refs/tags/v2", "0" * 40)),
                     f"{tag[:12]} tagger: Contributor", f"{tag[:12]} message:1: email")


class Setup(Remote):
    def test_without_the_private_deny_list_nothing_is_pushed(self):
        self.commit()
        self.deny.unlink()
        self.write({ex.DENY_FILE: DENY})
        result = self.check()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"the private deny list {self.deny} is missing", result.stderr)
        elsewhere = self.folder / "deny.txt"
        self.assertIn("is missing", self.check(env={ex.DENY_ENV: str(elsewhere)}).stderr)
        elsewhere.write_text(DENY)
        self.passed(self.check(env={ex.DENY_ENV: str(elsewhere)}), 1)
        self.assertIn("must be an absolute path", self.check(env={ex.DENY_ENV: "deny.txt"}).stderr)

    def test_a_private_remote_is_not_checked(self):
        self.commit(files={"NOTES.md": "notes\n"}, env=OTHER)
        self.refused(self.check())
        (self.deny.parent / push_check.PRIVATE_REMOTES).write_text(f"# private\n{self.remote}\n")
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("is listed in info/cm-private-remotes; not checked", result.stderr)
        self.refused(self.check(url=str(self.folder / "other.git")))

    def test_deletions_and_known_commits_pass(self):
        main = self.remote_main()
        self.passed(self.check(("(delete)", "0" * 40, "refs/heads/old", main)), 0)
        self.passed(self.check(("refs/heads/copy", main, "refs/heads/copy", "0" * 40)), 0)

    def test_many_findings_stop_early(self):
        for number in range(push_check.MAX_SHOWN + 5):
            self.commit(f"Change {number}", {"NOTES.md": f"{number}\n"}, env=OTHER)
        result = self.check()
        self.refused(result, "more", "stopped before checking every change")
        self.assertNotIn("private-path", result.stderr)

    def test_malformed_input_is_refused(self):
        result = subprocess.run([sys.executable, "-I", "-B", str(CHECK), "--repo", str(self.work), "origin",
                                 str(self.remote)], input="refs/heads/main abc\n", capture_output=True, text=True,
                                env=clean_env())
        self.assertEqual(result.returncode, 1)
        self.assertIn("line 1 of the input", result.stderr)

    def test_the_command_line_wrapper(self):
        script = Path(__file__).resolve().parent / "export-public.sh"
        result = subprocess.run(["bash", str(script)], capture_output=True, text=True)
        self.assertIn("check-push <remote> <url>", result.stdout)


if __name__ == "__main__":
    unittest.main()
