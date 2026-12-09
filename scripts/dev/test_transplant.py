"""Offline tests: `python3 -I -m unittest discover -s scripts/dev -p 'test_*.py'`.

transplant.py in a throwaway bare repository that holds a private history and an unrelated
GitHub history, with the result pushed through the installed hook to a stand-in for GitHub.
"""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "release"))
import export_public as ex  # noqa: E402
import test_export_public as base  # noqa: E402
import test_push_check as pc  # noqa: E402

TRANSPLANT = HERE / "transplant.py"
WRAPPER = HERE / "transplant.sh"
PRIVATE = {"Cargo.toml": "[workspace]\n", "src/lib.rs": "one\ntwo\nthree\n", "NOTES.md": "notes\n",
           "private/plan.md": "plan\n", ex.EXCLUDE_FILE: base.EXCLUDES, ex.ALLOW_FILE: "# none\n"}
DEV = {"GIT_AUTHOR_NAME": "Private Dev", "GIT_AUTHOR_EMAIL": "dev@example.com",
       "GIT_COMMITTER_NAME": "Private Dev", "GIT_COMMITTER_EMAIL": "dev@example.com",
       "GIT_AUTHOR_DATE": "1796290326 +0800", "GIT_COMMITTER_DATE": "1796290400 +0800"}
MESSAGE = "Add four\n\nWhy it matters.\n\n" + pc.CLAUDE + "\n"


class Transplant(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.private = self.folder / "private"
        base.git(self.folder, "init", "-q", str(self.private))
        self.base = self.commit(PRIVATE, "Private start")
        self.github = self.folder / "github"
        base.git(self.folder, "init", "-q", str(self.github))
        public = {path: text for path, text in PRIVATE.items() if path not in ("NOTES.md", "private/plan.md")}
        self.commit(dict(public, **{"README.md": "# App\n"}), "Claude Manager 0.9.1", self.github, base.ZOEFIX)
        self.work = self.folder / "work.git"
        base.git(self.folder, "init", "-q", "--bare", str(self.work))
        (self.work / "info" / ex.DENY_NAME).write_text(pc.DENY)

    def commit(self, files, message, folder=None, env=None):
        folder = folder or self.private
        for path, text in files.items():
            target = folder / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)
        base.git(folder, "add", "-A")
        base.git(folder, "commit", "-q", "--allow-empty", "-F", "-", data=message, env=dict(DEV, **(env or {})))
        return base.git(folder, "rev-parse", "HEAD")

    def fetch(self):
        base.git(self.work, "fetch", "-q", str(self.private), "+main:refs/heads/private")
        base.git(self.work, "fetch", "-q", str(self.github), "+main:refs/remotes/github/main")

    def run_transplant(self, *arguments):
        self.fetch()
        arguments = arguments or (self.base, "private", "github/main", "feature")
        return subprocess.run([sys.executable, "-I", "-B", str(TRANSPLANT), "--repo", str(self.work), *arguments],
                              capture_output=True, text=True, env=pc.clean_env())

    def body(self, sha):
        return base.git(self.work, "cat-file", "commit", sha).split("\n\n", 1)[1]

    def test_commits_move_by_zoefix_without_the_private_paths(self):
        first = self.commit({"src/lib.rs": "one\ntwo\nthree\nfour\n", "NOTES.md": "more\n"}, MESSAGE)
        self.commit({"private/plan.md": "only private\n"}, "Plan more")
        third = self.commit({"src/b.rs": "fn b() {}\n"}, "Add b\n\nCo-Authored-By: A <a@example.com>\n")
        result = self.run_transplant()
        self.assertEqual(result.returncode, 0, result.stderr)
        tip = result.stdout.strip()
        self.assertEqual(base.git(self.work, "rev-parse", "refs/heads/feature"), tip)
        self.assertIn("skipped, its changes are already there: Plan more", result.stderr)
        self.assertIn("feature passes the pre-push checks", result.stderr)
        log = base.git(self.work, "log", "--format=%an|%ae|%cn|%ce|%ad|%cd", "--date=raw", "github/main..feature")
        rows = log.splitlines()
        self.assertEqual(len(rows), 2)
        for row in rows:
            name, email, committer, committer_email, author_date, commit_date = row.split("|")
            self.assertEqual((name, email, committer, committer_email),
                             (ex.IDENTITY_NAME, ex.IDENTITY_EMAIL, ex.IDENTITY_NAME, ex.IDENTITY_EMAIL))
            self.assertEqual(author_date, "1796290326 +0000")
            self.assertTrue(commit_date.endswith(" +0000"))
        self.assertEqual(self.body(tip), base.git(self.private, "cat-file", "commit", third).split("\n\n", 1)[1])
        self.assertEqual(self.body(tip + "^"), base.git(self.private, "cat-file", "commit", first).split("\n\n", 1)[1])
        files = set(base.git(self.work, "ls-tree", "-r", "--name-only", "feature").splitlines())
        self.assertEqual(files, {"Cargo.toml", "README.md", "src/lib.rs", "src/b.rs", ex.EXCLUDE_FILE, ex.ALLOW_FILE})
        self.assertEqual(base.git(self.work, "show", "feature:src/lib.rs"), "one\ntwo\nthree\nfour")
        self.assertEqual(base.git(self.work, "rev-parse", "feature~2"), base.git(self.work, "rev-parse", "github/main"))

    def test_a_merge_on_the_private_line_becomes_one_commit(self):
        base.git(self.private, "switch", "-q", "-c", "side")
        self.commit({"src/side.rs": "fn side() {}\n"}, "Side")
        self.commit({"src/side2.rs": "fn side2() {}\n"}, "Side 2")
        base.git(self.private, "switch", "-q", "main")
        self.commit({"src/main.rs": "fn main() {}\n"}, "Main")
        base.git(self.private, "merge", "-q", "--no-edit", "side", env=DEV)
        result = self.run_transplant()
        self.assertEqual(result.returncode, 0, result.stderr)
        subjects = base.git(self.work, "log", "--format=%s %P", "github/main..feature").splitlines()
        self.assertEqual(len(subjects), 2)
        self.assertTrue(subjects[0].startswith("Merge branch 'side'"))
        self.assertEqual(len(subjects[0].split()) - len("Merge branch 'side'".split()), 1)
        files = base.git(self.work, "ls-tree", "-r", "--name-only", "feature", "src").splitlines()
        self.assertEqual(files, ["src/lib.rs", "src/main.rs", "src/side.rs", "src/side2.rs"])

    def test_a_conflict_stops_before_the_branch_exists(self):
        self.commit({"src/lib.rs": "one\nTWO\nthree\n"}, "Shout two")
        self.commit({"src/lib.rs": "one\nTWO\nthree\nfour\n"}, "Add four")
        conflicting = base.git(self.private, "rev-parse", "HEAD~1")
        self.commit({"src/lib.rs": "one\n2\nthree\n"}, "Number two", self.github, base.ZOEFIX)
        result = self.run_transplant()
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"Conflict replaying {conflicting[:12]} (Shout two) in 1 file(s):", result.stderr)
        self.assertIn("nothing before it was replayed", result.stderr)
        self.assertIn("CONFLICT (content): Merge conflict in src/lib.rs", result.stderr)
        self.assertNotIn("Auto-merging", result.stderr)
        self.assertIn("no branch was made", result.stderr)
        self.assertEqual(base.git(self.work, "branch", "--list", "feature"), "")
        self.assertEqual(self.run_transplant(conflicting, "private", "github/main", "feature").returncode, 0)

    def test_a_later_conflict_names_what_was_replayed(self):
        self.commit({"src/c.rs": "fn c() {}\n"}, "Add c")
        self.commit({"src/lib.rs": "one\nTWO\nthree\n"}, "Shout two")
        self.commit({"src/lib.rs": "one\n2\nthree\n"}, "Number two", self.github, base.ZOEFIX)
        result = self.run_transplant()
        self.assertEqual(result.returncode, 1)
        self.assertIn("the 1 commit(s) before it are replayed in", result.stderr)
        self.assertEqual(base.git(self.work, "branch", "--list", "feature"), "")

    def test_what_it_refuses_before_starting(self):
        self.commit({"src/b.rs": "fn b() {}\n"}, "Add b")
        side = self.folder / "unrelated"
        base.git(self.folder, "init", "-q", str(side))
        unrelated = self.commit({"x": "x\n"}, "Unrelated", side)
        base.git(self.work, "fetch", "-q", str(side), "+main:refs/heads/unrelated")
        cases = [((self.base, "private", "github/main", "bad..name"), "is not a valid branch name"),
                 ((self.base, "private", "github/main", "private"), "the branch private already exists"),
                 ((self.base, "nope", "github/main", "feature"), "the private head 'nope' is not a commit"),
                 ((unrelated, "private", "github/main", "feature"), "is not on the first-parent line"),
                 (("private", "private", "github/main", "feature"), "has no commits after its base"),
                 ((self.base, "private", "unrelated", "feature"), "must have " + ex.EXCLUDE_FILE)]
        for arguments, expected in cases:
            result = self.run_transplant(*arguments)
            self.assertEqual(result.returncode, 1, arguments)
            self.assertIn(expected, result.stderr)
        self.assertEqual(base.git(self.work, "branch", "--list", "feature"), "")

    def test_findings_keep_the_branch_but_say_the_push_will_be_refused(self):
        leak = self.commit({"src/leak.rs": f"// {base.CODENAME}\n"}, f"Ask {base.OUTSIDER}")
        result = self.run_transplant()
        self.assertEqual(result.returncode, 1)
        tip = base.git(self.work, "rev-parse", "feature")
        self.assertIn(f"{tip[:12]} message:1: email: {base.OUTSIDER}", result.stderr)
        self.assertIn(f"{tip[:12]} src/leak.rs:1: codename", result.stderr)
        self.assertIn("the pre-push check will refuse it", result.stderr)
        self.assertNotEqual(tip, leak)

    def test_the_branch_goes_through_the_hook_to_github(self):
        remote = self.folder / "github.git"
        base.git(self.folder, "init", "-q", "--bare", str(remote))
        base.git(self.github, "push", "-q", str(remote), "main")
        self.commit({"src/b.rs": "fn b() {}\n"}, MESSAGE)
        self.assertEqual(self.run_transplant().returncode, 0)
        installed = subprocess.run(["bash", str(HERE / "install-hooks.sh"), "--repo", str(self.work)],
                                   capture_output=True, text=True, env=pc.clean_env())
        self.assertEqual(installed.returncode, 0, installed.stderr)
        pushed = subprocess.run(["git", "-C", str(self.work), "push", str(remote), "feature"],
                                capture_output=True, text=True, env=pc.clean_env())
        self.assertEqual(pushed.returncode, 0, pushed.stderr)
        self.assertIn("1 new commit(s)", pushed.stderr)
        self.assertEqual(base.git(remote, "rev-parse", "feature"), base.git(self.work, "rev-parse", "feature"))

    def test_the_wrapper_explains_itself(self):
        result = subprocess.run(["bash", str(WRAPPER)], capture_output=True, text=True, env=dict(os.environ))
        self.assertEqual(result.returncode, 2)
        self.assertIn("Usage: scripts/dev/transplant.sh <private base> <private head> <GitHub base>", result.stdout)


if __name__ == "__main__":
    unittest.main()
