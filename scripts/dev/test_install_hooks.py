"""Offline tests: `python3 -I -m unittest discover -s scripts/dev -p 'test_*.py'`.

install-hooks.sh on throwaway repositories, and its hook in real `git push`es to a local bare
repository standing in for GitHub.
"""

from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
RELEASE = HERE.parent / "release"
sys.path.insert(0, str(RELEASE))
import export_public as ex  # noqa: E402
import test_export_public as base  # noqa: E402
import test_push_check as pc  # noqa: E402

INSTALL = HERE / "install-hooks.sh"
MARK = "# >>> cm-push-check"


def private_patterns():
    lines = (line.strip() for line in (RELEASE / "public-exclude.txt").read_text().splitlines())
    return [line for line in lines if line and not line.startswith("#")]


class Installed(pc.Remote):
    """The clone of pc.Remote with the hook installed."""

    def setUp(self):
        super().setUp()
        self.common = Path(base.git(self.work, "rev-parse", "--path-format=absolute", "--git-common-dir"))
        self.hook = self.common / "hooks" / "pre-push"
        (self.common / "info" / "exclude").write_text("# mine\n.scratch/\n")

    def install(self, *arguments, env=None):
        return subprocess.run(["bash", str(INSTALL), "--repo", str(self.work), *arguments], capture_output=True,
                              text=True, env=pc.clean_env(env))

    def push(self, *arguments, folder=None):
        return subprocess.run(["git", "-C", str(folder or self.work), "push", *(arguments or ("origin", "main"))],
                              capture_output=True, text=True, env=pc.clean_env())


class Install(Installed):
    def test_installs_the_hook_the_checker_and_the_private_paths(self):
        result = self.install("--private-remote", "ssh://git@example.test/private.git")
        self.assertEqual(result.returncode, 0, result.stderr)
        text = self.hook.read_text()
        self.assertTrue(text.startswith("#!/bin/sh\n" + MARK))
        self.assertTrue(self.hook.stat().st_mode & 0o111)
        for name in ("export_public.py", "push_scan.py", "push_check.py"):
            self.assertEqual((self.common / "hooks/cm-push-check" / name).read_text(), (RELEASE / name).read_text())
        exclude = (self.common / "info/exclude").read_text().splitlines()
        self.assertEqual(exclude[:2], ["# mine", ".scratch/"])
        self.assertEqual(exclude[3:-1], private_patterns())
        self.assertIn("Listed", result.stderr)
        remotes = (self.common / "info/cm-private-remotes").read_text().splitlines()
        self.assertEqual(remotes[1:], ["ssh://git@example.test/private.git"])
        self.assertIn("Pushes to origin are checked", result.stderr)

    def test_running_again_changes_nothing(self):
        arguments = ("--private-remote", str(self.remote))
        self.assertEqual(self.install(*arguments).returncode, 0)
        files = [self.hook, self.common / "info/exclude", self.common / "info/cm-private-remotes"]
        before = [path.read_text() for path in files]
        again = self.install(*arguments)
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual([path.read_text() for path in files], before)
        self.assertEqual(before[0].count(MARK), 1)
        self.assertIn("Updated the pre-push check", again.stderr)
        self.assertIn("Pushes to origin are not checked (listed as private)", again.stderr)

    def test_an_older_block_is_replaced_and_the_rest_kept(self):
        self.hook.parent.mkdir(exist_ok=True)
        self.hook.write_text(f"#!/bin/sh\n{MARK}: old\necho old\n# <<< cm-push-check\necho mine\n")
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        text = self.hook.read_text()
        self.assertNotIn("echo old", text)
        self.assertTrue(text.endswith("# <<< cm-push-check\necho mine\n"))
        self.assertIn("push_check.py", text)

    def test_a_hook_it_did_not_write_is_left_alone(self):
        self.hook.parent.mkdir(exist_ok=True)
        self.hook.write_text("#!/bin/sh\nexit 0\n")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(self.hook.read_text(), "#!/bin/sh\nexit 0\n")
        self.assertIn("left as it is", result.stderr)
        self.assertIn("push_check.py", result.stderr)
        self.assertIn(private_patterns()[0], (self.common / "info/exclude").read_text())

    def test_a_half_block_is_not_guessed_at(self):
        self.hook.parent.mkdir(exist_ok=True)
        self.hook.write_text(f"#!/bin/sh\n{MARK}\necho half\n")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("without '# <<< cm-push-check'", result.stderr)
        self.assertEqual(self.hook.read_text(), f"#!/bin/sh\n{MARK}\necho half\n")

    def test_hooks_elsewhere_and_a_missing_deny_list(self):
        base.git(self.work, "config", "core.hooksPath", str(self.folder / "elsewhere"))
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("core.hooksPath", result.stderr)
        self.assertFalse(self.hook.exists())
        base.git(self.work, "config", "--unset", "core.hooksPath")
        self.deny.unlink()
        result = self.install()
        self.assertEqual(result.returncode, 0)
        self.assertIn("is missing, so every checked push is refused", result.stderr)


class Hook(Installed):
    def setUp(self):
        super().setUp()
        self.assertEqual(self.install().returncode, 0)

    def test_a_clean_push_goes_through_and_a_leak_stops_it(self):
        clean = self.commit("Add a feature\n\n" + pc.CLAUDE + "\n", {"src/new.rs": "fn new() {}\n"})
        result = self.push()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("1 new commit(s) for origin pass the checks", result.stderr)
        self.assertEqual(self.remote_main(), clean)
        leak = self.commit(files={"src/new.rs": f"// {base.CODENAME}\n"})
        result = self.push()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{leak[:12]} src/new.rs:1: codename", result.stderr)
        self.assertEqual(self.remote_main(), clean)

    def test_every_worktree_has_it_and_new_branches_are_checked(self):
        tree = self.folder / "tree"
        base.git(self.work, "worktree", "add", "-q", "-b", "feature", str(tree))
        leak = self.commit(files={"NOTES.md": "notes\n"}, folder=tree)
        result = self.push("origin", "feature", folder=tree)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{leak[:12]} NOTES.md: private-path", result.stderr)
        self.assertEqual(base.git(self.remote, "branch", "--list", "feature"), "")

    def test_a_private_remote_and_a_missing_deny_list(self):
        self.commit(files={"NOTES.md": "notes\n"})
        self.deny.unlink()
        result = self.push()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is missing", result.stderr)
        self.assertEqual(self.install("--private-remote", str(self.remote)).returncode, 0)
        result = self.push()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("not checked", result.stderr)


if __name__ == "__main__":
    unittest.main()
