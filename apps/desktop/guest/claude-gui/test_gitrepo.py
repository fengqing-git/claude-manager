"""Checks gitrepo.py on scratch repositories made with real git. Run: python3 -I test_gitrepo.py

Where a test needs a git that hangs, floods or is missing, a script of that name stands first on
the PATH; everything else is the machine's git, kept away from the machine's own configuration.
"""

import os
import shutil
import signal
import subprocess
import threading
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

run_git = PROGRAM["run_git"]
ask_git = PROGRAM["ask_git"]
find_repository = PROGRAM["find_repository"]
managed_name = PROGRAM["managed_name"]
work_state = PROGRAM["work_state"]
changed_lines = PROGRAM["changed_lines"]
listed_worktrees = PROGRAM["listed_worktrees"]
relink_worktree = PROGRAM["relink_worktree"]
bounded = PROGRAM["bounded"]
ODD = "it's \"odd\" $(touch pwned) ;x"


class RunTest(ScratchCase):
    def stand_in(self, script):
        """Puts a script named git first on the PATH; None leaves a PATH with no git at all."""
        folder = os.path.join(self.scratch, "bin")
        os.makedirs(folder)
        if script is None:
            os.environ["PATH"] = folder
            return
        path = self.write(folder, "git", "#!/bin/sh\n" + script)
        os.chmod(path, 0o755)
        os.environ["PATH"] = folder + os.pathsep + os.environ["PATH"]

    def test_git_gets_its_arguments_as_a_list_with_no_shell_and_nothing_to_read(self):
        root = self.repository()
        tree = self.worktree(root, "x")
        calls, real = [], subprocess.Popen

        def popen(command, **options):
            calls.append((command, options))
            return real(command, **options)

        with mock.patch.object(subprocess, "Popen", popen):
            find_repository(tree)
            work_state(tree, "worktree-x")
            changed_lines(tree)
            listed_worktrees(root)
            PROGRAM["is_ignored"](root)
        self.assertEqual(len(calls), 6)
        quiet = subprocess.DEVNULL
        for command, options in calls:
            self.assertEqual(command[:6], ["git", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-C"])
            self.assertIn(command[6], (root, tree))
            self.assertTrue(all(isinstance(word, str) for word in command))
            environment = options.pop("env")
            self.assertEqual(options, {"stdin": quiet, "stdout": subprocess.PIPE, "stderr": quiet, "start_new_session": False})
            given = {name: environment[name] for name in PROGRAM["GIT_SETTINGS"]}
            self.assertEqual(given, {"GIT_OPTIONAL_LOCKS": "0", "GIT_TERMINAL_PROMPT": "0", "GIT_PAGER": "cat", "LC_ALL": "C"})
            self.assertEqual(environment["HOME"], os.environ["HOME"])

    def test_what_git_is_given_and_what_comes_back(self):
        notes = os.path.join(self.scratch, "notes")
        os.makedirs(notes)
        self.stand_in(
            f'printf "%s\\n" "$@" > "{notes}/arguments"\nenv > "{notes}/environment"\ncat > "{notes}/input"\n'
            "echo secret-error >&2\nprintf 'printed\\n'\nexit 3\n"
        )
        self.assertEqual(run_git(self.scratch, ["status", "--", ODD]), (3, b"printed\n"))
        with open(os.path.join(notes, "arguments"), encoding="utf-8") as file:
            self.assertEqual(file.read().split("\n")[4:-1], ["-C", self.scratch, "status", "--", ODD])
        with open(os.path.join(notes, "environment"), encoding="utf-8") as file:
            self.assertLessEqual({"GIT_OPTIONAL_LOCKS=0", "GIT_PAGER=cat", "LC_ALL=C"}, set(file.read().split("\n")))
        self.assertEqual(os.path.getsize(os.path.join(notes, "input")), 0)
        self.assertEqual(os.listdir(self.scratch).count("pwned"), 0)

    def test_a_git_that_does_not_end_is_killed_and_what_it_printed_is_kept(self):
        waiting = os.path.join(self.scratch, "waiting")
        limited, real = [], subprocess.Popen

        def popen(command, **options):
            # A busy machine may take longer than the limit to get the stand-in there, so the limit
            # counts from then on.
            process, deadline = real(command, **options), time.monotonic() + 30
            while not os.path.exists(waiting) and time.monotonic() < deadline:
                time.sleep(0.01)
            limited.append(time.monotonic())
            return process

        # The wait is the stand-in itself, so the kill leaves nothing behind.
        for script, printed in (
            ("", b""),
            ("printf partial\n", b"partial"),
            # Done printing, but it never goes.
            ("exec >&-\n", b""),
        ):
            shutil.rmtree(os.path.join(self.scratch, "bin"), ignore_errors=True)
            self.stand_in(f'{script}: > "{waiting}"\nexec sleep 30\n')
            with mock.patch.object(subprocess, "Popen", popen):
                self.assertEqual(run_git(self.scratch, ["status"], 0.3), (None, printed), script)
            self.assertLess(time.monotonic() - limited.pop(), 5)
            os.remove(waiting)

    def test_a_run_is_known_as_the_bridges_own_while_it_lasts(self):
        notes = self.write(self.scratch, "notes/pid", "")
        self.stand_in(f'echo $$ > "{notes}"\nexec sleep 30\n')
        running_gits = PROGRAM["running_gits"]
        ended = []
        run = threading.Thread(target=lambda: ended.append(run_git(self.scratch, ["status"], 20)))
        run.start()
        pid, deadline = None, time.monotonic() + 10
        while pid not in running_gits:
            self.assertLess(time.monotonic(), deadline)
            time.sleep(0.01)
            with open(notes, encoding="utf-8") as file:
                pid = int(file.read() or 0) or None
        os.kill(pid, signal.SIGTERM)
        run.join(10)
        self.assertEqual(ended, [(-signal.SIGTERM, b"")])
        self.assertNotIn(pid, running_gits)

    def test_a_question_git_never_answered_is_not_taken_for_a_no(self):
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (None, b"")}):
            with self.assertRaises(TimeoutError):
                ask_git(self.scratch, ["rev-parse", "HEAD"])
            with self.assertRaises(TimeoutError):
                find_repository(self.scratch)

    def test_a_flood_is_cut_at_the_limit_and_the_run_still_ends(self):
        self.stand_in("head -c 3145728 /dev/zero\nexit 7\n")
        code, printed = run_git(self.scratch, ["status"], 20)
        self.assertEqual((code, len(printed)), (7, PROGRAM["MAX_GIT_OUTPUT"]))

    def test_a_run_ends_with_the_budget_of_its_command(self):
        self.stand_in("exec sleep 30\n")
        started = time.monotonic()
        with bounded(0.3):
            self.assertEqual(run_git(self.scratch, ["status"], 20), (None, b""))
        self.assertLess(time.monotonic() - started, 5)

    def test_past_its_budget_a_command_starts_no_git(self):
        with bounded(0), mock.patch.object(subprocess, "Popen", side_effect=AssertionError("git ran")):
            self.assertEqual(run_git(self.scratch, ["status"]), (None, b""))
            with self.assertRaises(TimeoutError):
                ask_git(self.scratch, ["rev-parse", "HEAD"])

    def test_outside_a_budget_each_run_has_only_its_own_limit(self):
        root = self.repository()
        with bounded(None):
            self.assertEqual(ask_git(root, ["rev-parse", "--abbrev-ref", "HEAD"]), "main")
        with bounded(0):
            pass
        self.assertIsNone(PROGRAM["git_deadline"].at)
        self.assertEqual(ask_git(root, ["rev-parse", "--abbrev-ref", "HEAD"]), "main")
        # Each thread answers a command of its own: one's budget is not another's.
        seen = []
        with bounded(0):
            other = threading.Thread(target=lambda: seen.append(ask_git(root, ["rev-parse", "--abbrev-ref", "HEAD"])))
            other.start()
            other.join(30)
        self.assertEqual(seen, ["main"])

    def test_no_git_is_told_apart_from_a_git_that_says_no(self):
        self.stand_in(None)
        with self.assertRaises(PROGRAM["NoGit"]):
            run_git(self.scratch, ["status"])

    def test_names_with_spaces_quotes_and_dollars_reach_git_as_they_are(self):
        root = self.repository(ODD)
        tree = self.worktree(root, ODD, "worktree-odd")
        self.write(tree, ODD)
        self.assertEqual(find_repository(tree).root, root)
        self.assertEqual(work_state(tree, "worktree-odd"), (1, 0))
        self.assertEqual(managed_name(root, tree), ODD)
        self.assertEqual([entry["worktree"] for entry in listed_worktrees(root)], [root, tree])
        self.assertEqual(os.listdir(self.scratch).count("pwned"), 0)
        self.assertEqual(os.listdir(root).count("pwned"), 0)

    def test_what_the_repository_would_have_git_run_is_not_run(self):
        root = self.repository()
        tree = self.worktree(root, "x")
        marker = os.path.join(self.scratch, "ran")
        monitor = self.write(self.scratch, "monitor", f'#!/bin/sh\necho monitor >> "{marker}"\nprintf "/\\0"\n')
        os.chmod(monitor, 0o755)
        self.git(root, "config", "core.fsmonitor", monitor)
        self.assertEqual(work_state(tree, "worktree-x"), (0, 0))
        self.assertEqual(changed_lines(tree), (0, 0))
        self.assertFalse(os.path.exists(marker))
        # The scene does what it is meant to: a plain git runs it.
        self.git(tree, "status")
        self.assertTrue(os.path.exists(marker))


class RepositoryTest(ScratchCase):
    def test_finds_the_root_from_the_folder_a_subfolder_and_a_linked_worktree(self):
        root = self.repository()
        os.makedirs(os.path.join(root, "deep", "er"))
        tree = self.worktree(root, "x")
        common = os.path.join(root, ".git")
        main = (root, common, common, root)
        self.assertEqual(tuple(find_repository(root)), main)
        self.assertEqual(tuple(find_repository(os.path.join(root, "deep", "er"))), main)
        linked = (tree, os.path.join(common, "worktrees", "x"), common, root)
        self.assertEqual(tuple(find_repository(tree)), linked)
        os.makedirs(os.path.join(tree, "deep"))
        self.assertEqual(tuple(find_repository(os.path.join(tree, "deep"))), linked)

    def test_a_folder_in_no_repository_and_repositories_of_other_shapes_are_none(self):
        root = self.repository()
        plain = os.path.join(self.scratch, "plain")
        bare = os.path.join(self.scratch, "bare.git")
        apart = os.path.join(self.scratch, "apart")
        for folder in (plain, bare, apart):
            os.makedirs(folder)
        self.git(bare, "init", "--quiet", "--bare")
        self.git(apart, "init", "--quiet", "--separate-git-dir", os.path.join(self.scratch, "apart-git"))
        for folder in (plain, bare, apart, os.path.join(root, ".git"), os.path.join(self.scratch, "missing")):
            self.assertIsNone(find_repository(folder), folder)

    def test_a_repository_whose_path_the_wire_cannot_carry_is_an_error_not_an_answer(self):
        root = self.repository("bell\x07")
        with self.assertRaises(ValueError):
            find_repository(root)
        # A newline in the name leaves more lines than git was asked for.
        self.assertIsNone(find_repository(self.repository("two\nlines")))

    def test_plain_paths_and_branches(self):
        is_plain_path, as_branch = PROGRAM["is_plain_path"], PROGRAM["as_branch"]
        for good in ("/", "/a", "/a/b c/d'e\"f", "/a/.b/..c", "/" + "x" * 4095, "/專案/程式"):
            self.assertTrue(is_plain_path(good), good)
        for bad in (
            "",
            "a",
            "a/b",
            "./a",
            "//a",
            "/a/",
            "/a//b",
            "/a/./b",
            "/a/../b",
            "/a/..",
            "/" + "x" * 4096,
            "/a\nb",
            "/a\x00b",
            "/a\x7fb",
            "/a\x85b",
            "/a\udc80b",
            None,
            7,
            ["/a"],
            {"path": "/a"},
            b"/a",
        ):
            self.assertFalse(is_plain_path(bad), bad)
        for good in ("main", "feature/x", "分支", "x" * 256):
            self.assertEqual(as_branch(good), good)
        for bad in ("", "x" * 257, "a\nb", "a\x1bb", "a\udcffb", None, 1, ["main"]):
            self.assertIsNone(as_branch(bad), bad)

    def test_lists_every_working_tree_with_what_git_says_of_it(self):
        root = self.repository()
        tree = self.worktree(root, "x")
        loose = os.path.join(root, ".claude", "worktrees", "loose")
        self.git(root, "worktree", "add", "--quiet", "--detach", loose)
        held = self.worktree(root, "held")
        self.git(root, "worktree", "lock", "--reason", "two\nlines", held)
        gone = self.worktree(root, "gone")
        shutil.rmtree(gone)
        entries = {entry["worktree"]: entry for entry in listed_worktrees(root)}
        self.assertEqual(list(entries), [root, gone, held, loose, tree])
        entry_branch = PROGRAM["entry_branch"]
        self.assertEqual([entry_branch(entries[path]) for path in (root, tree, loose)], ["main", "worktree-x", None])
        self.assertEqual(entries[held]["locked"], "two\nlines")
        self.assertIn("detached", entries[loose])
        self.assertIn("prunable", entries[gone])
        self.assertEqual([name for name in ("locked", "prunable", "detached", "bare") if name in entries[tree]], [])

    def test_an_answer_git_did_not_finish_loses_its_last_entry(self):
        whole = b"worktree /a\0HEAD 1\0branch refs/heads/main\0\0worktree /b\0HEAD 2\0detached\0\0"
        for printed, paths in ((whole, ["/a", "/b"]), (whole[:-1], ["/a"]), (whole[:-9], ["/a"]), (b"", [])):
            with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments, out=printed: (0, out)}):
                self.assertEqual([entry["worktree"] for entry in listed_worktrees("/a")], paths)
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (128, b"")}):
            with self.assertRaises(ValueError):
                listed_worktrees("/a")


class ManagedTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "x")

    def test_a_worktree_under_the_clis_folder_is_named_by_its_path_below_it(self):
        self.assertEqual(managed_name(self.root, self.tree), "x")
        nested = self.worktree(self.root, "team/fix", "worktree-team-fix")
        self.assertEqual(managed_name(self.root, nested), "team/fix")

    def test_anything_else_is_not_the_clis(self):
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        folder = os.path.join(self.root, ".claude", "worktrees")
        missing = os.path.join(folder, "missing")
        for path in (outside, self.root, folder, missing, self.tree + "/", folder + "/../worktrees/x", "x", None):
            self.assertIsNone(managed_name(self.root, path), path)
        self.assertIsNone(managed_name(self.root, self.write(folder, "file")))

    def test_a_link_at_the_dot_claude_folder_is_not_followed(self):
        os.rename(os.path.join(self.root, ".claude"), os.path.join(self.root, "elsewhere"))
        os.symlink("elsewhere", os.path.join(self.root, ".claude"))
        self.assertEqual(listed_worktrees(self.root)[1]["worktree"], self.tree)
        self.assertTrue(os.path.isdir(self.tree))
        self.assertIsNone(managed_name(self.root, self.tree))

    def test_a_link_at_the_worktrees_folder_is_not_followed(self):
        folder = os.path.join(self.root, ".claude", "worktrees")
        os.rename(folder, os.path.join(self.scratch, "elsewhere"))
        os.symlink(os.path.join(self.scratch, "elsewhere"), folder)
        self.assertTrue(os.path.isdir(self.tree))
        self.assertIsNone(managed_name(self.root, self.tree))

    def test_a_link_at_the_worktree_is_not_followed(self):
        other = self.worktree(self.root, "y")
        link = os.path.join(self.root, ".claude", "worktrees", "z")
        os.symlink(other, link)
        outside = os.path.join(self.scratch, "outside")
        os.rename(self.tree, outside)
        os.symlink(outside, self.tree)
        for path in (self.tree, link):
            self.assertTrue(os.path.isdir(path))
            self.assertIsNone(managed_name(self.root, path), path)
        # The worktree a link leads to is still its own.
        self.assertEqual(managed_name(self.root, other), "y")


class StateTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "x")

    def test_a_new_worktree_holds_nothing(self):
        self.assertEqual(work_state(self.tree, "worktree-x"), (0, 0))
        self.assertEqual(changed_lines(self.tree), (0, 0))

    def test_changed_and_new_files_are_counted_by_the_line_of_git_status(self):
        self.write(self.tree, "README.md", "one\ntwo\nthree\n")
        self.write(self.tree, "new.txt")
        self.write(self.tree, "folder/a.txt")
        self.write(self.tree, "folder/b.txt")
        self.commit(self.root, "elsewhere.txt")
        self.assertEqual(work_state(self.tree, "worktree-x"), (3, 0))
        # Lines of tracked files only, as `git diff` counts them.
        self.assertEqual(changed_lines(self.tree), (3, 1))
        self.git(self.tree, "add", "-A")
        self.assertEqual(work_state(self.tree, "worktree-x"), (4, 0))
        self.assertEqual(changed_lines(self.tree), (6, 1))

    def test_commits_count_while_only_this_worktree_has_them(self):
        self.commit(self.tree, "one.txt")
        self.commit(self.tree, "two.txt")
        self.assertEqual(work_state(self.tree, "worktree-x"), (0, 2))
        # Pushed: a remote's branch has them now.
        self.git(self.root, "update-ref", "refs/remotes/origin/worktree-x", "worktree-x~1")
        self.assertEqual(work_state(self.tree, "worktree-x"), (0, 1))
        self.git(self.root, "branch", "kept", "worktree-x")
        self.assertEqual(work_state(self.tree, "worktree-x"), (0, 0))

    def test_a_worktree_on_no_branch_counts_what_no_branch_has(self):
        loose = os.path.join(self.root, ".claude", "worktrees", "loose")
        self.git(self.root, "worktree", "add", "--quiet", "--detach", loose)
        self.assertEqual(work_state(loose, None), (0, 0))
        self.commit(loose, "one.txt")
        self.assertEqual(work_state(loose, None), (0, 1))

    def test_a_branch_of_other_letters_than_the_plain_ones_is_not_counted(self):
        for branch in ("fix@home", "q'$(x)", "分支"):
            self.git(self.tree, "checkout", "--quiet", "-b", branch)
            self.commit(self.tree, f"{len(branch)}.txt")
            self.assertEqual(work_state(self.tree, branch), (0, None), branch)

    def test_what_git_would_not_say_is_unknown_not_zero(self):
        plain = os.path.join(self.scratch, "plain")
        os.makedirs(plain)
        self.assertEqual(work_state(plain, "main"), (None, None))
        self.assertEqual(changed_lines(plain), (None, None))
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (0, b"many\n")}):
            self.assertEqual(work_state(self.tree, "worktree-x"), (1, None))

    def test_counts_stop_at_what_the_wire_carries(self):
        flood = b"?? a\n" * 5 + b"9999999999\n"
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (0, flood), "MAX_COUNT": 4}):
            self.assertEqual(work_state(self.tree, "worktree-x"), (4, None))
        shortstat = b" 3 files changed, 123456789 insertions(+), 2 deletions(-)\n"
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (0, shortstat)}):
            self.assertEqual(changed_lines(self.tree), (1000000, 2))
            self.assertEqual(PROGRAM["git_count"](self.tree, []), None)
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (0, b"7000000\n")}):
            self.assertEqual(PROGRAM["git_count"](self.tree, []), 1000000)

    def test_tells_whether_git_ignores_the_clis_folder(self):
        is_ignored = PROGRAM["is_ignored"]
        self.assertIs(is_ignored(self.root), False)
        self.write(self.root, ".gitignore", ".claude/worktrees/\n")
        self.assertIs(is_ignored(self.root), True)
        self.assertIsNone(is_ignored(self.scratch))


class RelinkTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "x")

    def pointer(self, tree=None):
        with open(os.path.join(tree or self.tree, ".git"), encoding="utf-8", newline="") as file:
            return file.read()

    def assert_git_works(self, tree):
        self.assertEqual(self.git(tree, "rev-parse", "--show-toplevel"), tree)
        self.git(tree, "status", "--porcelain")
        self.assertIn(tree, self.git(self.root, "worktree", "list", "--porcelain"))

    def leftovers(self, tree):
        return [name for name in os.listdir(tree) if name.startswith(".git.")]

    def test_the_clis_worktree_names_its_git_folder_relative_to_itself_and_git_still_works(self):
        self.write(self.tree, "new.txt")
        self.assertEqual(self.pointer(), f"gitdir: {self.root}/.git/worktrees/x\n")
        mode = os.stat(os.path.join(self.tree, ".git")).st_mode
        self.assertTrue(relink_worktree(self.root, self.tree))
        self.assertEqual(self.pointer(), "gitdir: ../../../.git/worktrees/x\n")
        self.assertEqual(os.stat(os.path.join(self.tree, ".git")).st_mode, mode)
        self.assert_git_works(self.tree)
        self.assertEqual(work_state(self.tree, "worktree-x"), (1, 0))
        self.assertEqual(self.leftovers(self.tree), [])
        # Already relative: nothing more to do.
        self.assertFalse(relink_worktree(self.root, self.tree))
        self.assertEqual(self.pointer(), "gitdir: ../../../.git/worktrees/x\n")

    def test_a_deeper_worktree_climbs_as_far_as_it_lies_below_the_root(self):
        nested = self.worktree(self.root, "team/fix", "worktree-team-fix")
        git_dir = self.pointer(nested)[len("gitdir: ") : -1]
        self.assertTrue(relink_worktree(self.root, nested))
        self.assertEqual(self.pointer(nested), f"gitdir: ../../../../.git/worktrees/{os.path.basename(git_dir)}\n")
        self.assert_git_works(nested)

    def test_a_pointer_anywhere_else_is_left_as_it_is(self):
        other = self.repository("other")
        foreign = self.worktree(other, "x")
        own = f"{self.root}/.git/worktrees/x"
        for text in (
            self.pointer(foreign),
            "gitdir: /etc\n",
            f"gitdir: {self.root}/.git/modules/x\n",
            f"gitdir: {self.root}/.git/worktrees\n",
            f"gitdir: {self.root}/.git/worktrees/\n",
            f"gitdir: {own}/deeper\n",
            f"gitdir: {self.root}/.git/worktrees/../worktrees/x\n",
            f"gitdir: {self.root}/.git/worktrees/x..y\n",
            f"gitdir: {own}\r\n",
            f"gitdir: {own}\nmore\n",
            f"{own}\n",
            "",
        ):
            with open(os.path.join(self.tree, ".git"), "w", encoding="utf-8", newline="") as file:
                file.write(text)
            self.assertFalse(relink_worktree(self.root, self.tree), text)
            self.assertEqual(self.pointer(), text)
        self.assertEqual(self.leftovers(self.tree), [])
        # The other repository's own worktree is not this repository's to change either.
        self.assertFalse(relink_worktree(self.root, foreign))
        self.assertTrue(self.pointer(foreign).startswith(f"gitdir: {other}/"))

    def test_what_is_no_plain_file_or_no_worktree_of_the_clis_is_left_alone(self):
        dot_git = os.path.join(self.tree, ".git")
        os.rename(dot_git, os.path.join(self.scratch, "pointer"))
        os.symlink(os.path.join(self.scratch, "pointer"), dot_git)
        self.assertFalse(relink_worktree(self.root, self.tree))
        self.assertTrue(os.path.islink(dot_git))
        os.remove(dot_git)
        os.makedirs(dot_git)
        self.assertFalse(relink_worktree(self.root, self.tree))
        self.assertTrue(os.path.isdir(dot_git))
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        before = self.pointer(outside)
        for path in (outside, self.root, os.path.join(self.root, ".claude", "worktrees", "missing"), "relative"):
            self.assertFalse(relink_worktree(self.root, path), path)
        self.assertEqual(self.pointer(outside), before)

    def test_a_worktree_reached_through_a_link_is_left_alone(self):
        moved = os.path.join(self.scratch, "moved")
        os.rename(self.tree, moved)
        os.symlink(moved, self.tree)
        before = self.pointer(moved)
        self.assertFalse(relink_worktree(self.root, self.tree))
        self.assertEqual(self.pointer(moved), before)

    def test_a_file_that_changed_meanwhile_stays_as_it_became(self):
        dot_git = os.path.join(self.tree, ".git")
        real = os.write

        def write(descriptor, data):
            # Someone puts a file of their own in its place while the new one is written.
            os.remove(dot_git)
            with open(dot_git, "w", encoding="utf-8") as file:
                file.write("gitdir: theirs\n")
            return real(descriptor, data)

        with mock.patch.object(os, "write", write):
            self.assertFalse(relink_worktree(self.root, self.tree))
        self.assertEqual(self.pointer(), "gitdir: theirs\n")
        self.assertEqual(self.leftovers(self.tree), [])


if __name__ == "__main__":
    unittest.main()
