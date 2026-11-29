"""Checks what worktrees.py reads, on scratch repositories made with real git: the folder's
repository, the list, a session's worktree, and where a worktree's sessions are kept.
Run: python3 -I test_worktrees.py

What it changes (removing a worktree, the exclude file) is in test_worktree_removal.py.
"""

import contextlib
import json
import os
import queue
import shutil
import threading
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

repo_info = PROGRAM["repo_info"]
list_worktrees = PROGRAM["list_worktrees"]
worktree_status = PROGRAM["worktree_status"]
session_folder = PROGRAM["session_folder"]
project_folder = PROGRAM["project_folder"]
OTHER = "aaaaaaaa-2222-4333-8444-555555555555"
NOT_A_REPOSITORY = {"state": "not_repository", "root": None, "branch": None, "head": None}


@contextlib.contextmanager
def standing_in(folder):
    """The bridge answers for the folder it was started in."""
    previous = os.getcwd()
    os.chdir(folder)
    try:
        yield
    finally:
        os.chdir(previous)


class RepoInfoTest(ScratchCase):
    def info(self, folder):
        answer = repo_info(folder)
        self.assertEqual(answer.pop("type"), "repo_info")
        return answer

    def test_a_repository_tells_its_root_branch_and_head(self):
        root = self.repository()
        head = self.git(root, "rev-parse", "HEAD")
        answer = self.info(root)
        self.assertRegex(answer["head"], "^[0-9a-f]{4,40}$")
        self.assertTrue(head.startswith(answer.pop("head")))
        expected = {"state": "ready", "root": root, "branch": "main", "defaultBranch": None, "isIgnored": False}
        self.assertEqual(answer, expected)

    def test_a_subfolder_and_a_linked_worktree_answer_for_the_same_root(self):
        root = self.repository()
        os.makedirs(os.path.join(root, "packages", "web"))
        tree = self.worktree(root, "x")
        self.commit(tree, "one.txt")
        below = self.info(os.path.join(root, "packages", "web"))
        self.assertEqual((below["state"], below["root"], below["branch"]), ("ready", root, "main"))
        linked = self.info(tree)
        self.assertEqual((linked["state"], linked["root"], linked["branch"]), ("ready", root, "worktree-x"))
        self.assertNotEqual(linked["head"], below["head"])

    def test_a_folder_in_no_repository_says_so(self):
        plain = os.path.join(self.scratch, "plain")
        os.makedirs(plain)
        self.assertEqual(self.info(plain), {**NOT_A_REPOSITORY, "defaultBranch": None, "isIgnored": None})

    def test_a_repository_without_commits_is_not_ready(self):
        empty = os.path.join(self.scratch, "empty")
        os.makedirs(empty)
        self.git(empty, "init", "--quiet", "--initial-branch=trunk")
        answer = self.info(empty)
        self.assertEqual((answer["state"], answer["root"], answer["branch"], answer["head"]), ("no_commits", empty, "trunk", None))

    def test_a_detached_head_has_no_branch(self):
        root = self.repository()
        self.git(root, "checkout", "--quiet", "--detach")
        answer = self.info(root)
        self.assertEqual((answer["state"], answer["branch"]), ("ready", None))
        self.assertRegex(answer["head"], "^[0-9a-f]{4,40}$")

    def test_the_default_branch_is_what_the_remote_points_at(self):
        root = self.repository()
        self.assertIsNone(self.info(root)["defaultBranch"])
        self.git(root, "update-ref", "refs/remotes/origin/trunk", "HEAD")
        self.assertIsNone(self.info(root)["defaultBranch"])
        self.git(root, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk")
        self.assertEqual(self.info(root)["defaultBranch"], "trunk")
        # A local branch of the same name makes git spell the remote's out.
        self.git(root, "branch", "origin/trunk")
        self.assertEqual(self.info(root)["defaultBranch"], "trunk")

    def test_tells_whether_the_clis_folder_is_ignored(self):
        root = self.repository()
        self.assertIs(self.info(root)["isIgnored"], False)
        self.write(root, ".git/info/exclude", "/.claude/worktrees/\n")
        self.assertIs(self.info(root)["isIgnored"], True)
        self.assertIs(self.info(self.worktree(root, "x"))["isIgnored"], True)

    def test_a_linux_without_git_says_so(self):
        root = self.repository()
        empty = os.path.join(self.scratch, "bin")
        os.makedirs(empty)
        with mock.patch.dict(os.environ, {"PATH": empty}):
            self.assertEqual(self.info(root), {**NOT_A_REPOSITORY, "state": "no_git", "defaultBranch": None, "isIgnored": None})

    def test_what_git_answers_out_of_shape_is_left_out(self):
        answers = {
            ("rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"): "/r\n/r/.git\n/r/.git\n",
            ("rev-parse", "--verify", "--quiet", "HEAD^{commit}"): "0123abc\n",
            ("rev-parse", "--short", "HEAD"): "not a commit id\n",
            ("symbolic-ref", "--quiet", "--short", "HEAD"): "bad\x1bbranch\n",
            ("symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"): "upstream/main\n",
            ("check-ignore", "--quiet", "--", ".claude/worktrees/probe"): "",
        }
        with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (0, answers[tuple(arguments)].encode())}):
            answer = self.info("/r")
        expected = {"state": "ready", "root": "/r", "branch": None, "head": None, "defaultBranch": None, "isIgnored": True}
        self.assertEqual(answer, expected)


class ListTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.proc = os.path.join(self.scratch, "proc")

    def rows(self, folder=None, has_detail=True, **options):
        answer = list_worktrees(folder or self.root, has_detail, self.proc, **options)
        self.assertEqual(answer["type"], "worktree_list")
        return answer["worktrees"], answer["isPartial"]

    def stand(self, pid, folder):
        """A process of that number standing in a folder, as /proc shows one."""
        os.makedirs(os.path.join(self.proc, pid))
        os.symlink(folder, os.path.join(self.proc, pid, "cwd"))

    def test_a_row_tells_what_git_and_the_cli_know_of_a_worktree(self):
        tree = self.worktree(self.root, "fix-login")
        self.write(tree, "README.md", "changed\n")
        self.write(tree, "new.txt")
        self.commit(tree, "one.txt")
        self.commit(tree, "two.txt")
        self.session(tree, mtime=1794648896)
        rows, is_partial = self.rows()
        expected = {
            "path": tree,
            "name": "fix-login",
            "branch": "worktree-fix-login",
            "changes": 2,
            "ahead": 2,
            "lastActiveAt": 1794648896000,
            "session": KEY,
            "isBusy": False,
            "isLocked": False,
        }
        self.assertEqual((rows, is_partial), ([expected], False))
        # Every row goes on the wire as it is.
        json.dumps(rows, ensure_ascii=False).encode()

    def test_without_detail_git_is_not_asked_about_each_worktree(self):
        tree = self.worktree(self.root, "x")
        self.write(tree, "new.txt")
        asked = []
        real = PROGRAM["run_git"]

        def git(folder, arguments, *more):
            asked.append(folder)
            return real(folder, arguments, *more)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            rows, _ = self.rows(has_detail=False)
        self.assertEqual((rows[0]["changes"], rows[0]["ahead"], asked), (None, None, [self.root, self.root]))
        self.assertEqual(self.rows()[0][0]["changes"], 1)

    def test_only_the_clis_own_worktrees_are_listed(self):
        kept = self.worktree(self.root, "kept")
        loose = os.path.join(self.root, ".claude", "worktrees", "loose")
        self.git(self.root, "worktree", "add", "--quiet", "--detach", loose)
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", os.path.join(self.scratch, "outside"))
        shutil.rmtree(self.worktree(self.root, "deleted"))
        moved = self.worktree(self.root, "moved")
        os.rename(moved, os.path.join(self.scratch, "moved"))
        os.symlink(os.path.join(self.scratch, "moved"), moved)
        self.worktree(self.root, "bell\x07", "worktree-bell")
        os.makedirs(os.path.join(self.root, ".claude", "worktrees", "plain-folder"))
        rows, is_partial = self.rows()
        self.assertEqual([(row["path"], row["name"], row["branch"]) for row in rows], [(kept, "kept", "worktree-kept"), (loose, "loose", None)])
        self.assertFalse(is_partial)

    def test_the_worktree_the_tab_itself_stands_in_is_left_out(self):
        first, second = self.worktree(self.root, "first"), self.worktree(self.root, "second")
        os.makedirs(os.path.join(first, "deep"))
        rows, _ = self.rows(os.path.join(first, "deep"))
        self.assertEqual([row["path"] for row in rows], [second])
        self.assertEqual([row["path"] for row in self.rows(os.path.join(self.root))[0]], [first, second])

    def test_a_locked_worktree_and_one_a_process_stands_in_say_so(self):
        held, used, free = (self.worktree(self.root, name) for name in ("held", "used", "used-not"))
        self.git(self.root, "worktree", "lock", held)
        os.makedirs(os.path.join(used, "deep"))
        self.stand("4242", os.path.join(used, "deep"))
        self.stand("77", self.root)
        # Neither a process, nor one that tells where it stands.
        self.stand("self", free)
        os.makedirs(os.path.join(self.proc, "99"))
        rows = {row["name"]: (row["isLocked"], row["isBusy"]) for row in self.rows()[0]}
        self.assertEqual(rows, {"held": (True, False), "used": (False, True), "used-not": (False, False)})

    def test_the_newest_conversation_somebody_wrote_in_names_the_row(self):
        tree = self.worktree(self.root, "x")
        self.session(tree, KEY, mtime=1000)
        self.session(tree, OTHER, mtime=2000)
        # Newer still, but nobody wrote in it; and a link is never read.
        empty = self.session(tree, "bbbbbbbb-2222-4333-8444-555555555555", mtime=3000)
        with open(empty, "w", encoding="utf-8") as file:
            file.write('{"type":"mode","mode":"default"}\n')
        os.utime(empty, (3000, 3000))
        os.symlink(empty, os.path.join(os.path.dirname(empty), "cccccccc-2222-4333-8444-555555555555.jsonl"))
        row = self.rows(has_detail=False)[0][0]
        self.assertEqual((row["session"], row["lastActiveAt"]), (OTHER, 2000 * 1000))
        with mock.patch.dict(PROGRAM, {"MAX_SESSIONS_TRIED": 1}):
            row = self.rows(has_detail=False)[0][0]
        self.assertIsNone(row["session"])

    def test_a_worktree_nobody_talked_in_tells_when_its_head_was_written(self):
        tree = self.worktree(self.root, "x")
        head = os.path.join(self.root, ".git", "worktrees", "x", "HEAD")
        os.utime(head, (5000, 5000))
        row = self.rows(has_detail=False)[0][0]
        self.assertEqual((row["session"], row["lastActiveAt"]), (None, 5000 * 1000))
        # The worktree's own file says where that is: one pointing out of the repository is not believed.
        elsewhere = os.path.join(self.scratch, "elsewhere", "worktrees", "x")
        self.write(elsewhere, "HEAD")
        for pointer in (f"gitdir: {elsewhere}\n", "gitdir: /etc\n", "nothing\n", ""):
            self.write(tree, ".git", pointer)
            self.assertIsNone(PROGRAM["head_time"](tree, os.path.join(self.root, ".git")), pointer)
        os.remove(os.path.join(tree, ".git"))
        os.symlink(head, os.path.join(tree, ".git"))
        self.assertIsNone(PROGRAM["head_time"](tree, os.path.join(self.root, ".git")))

    def test_more_worktrees_than_the_list_holds_are_cut_and_said_so(self):
        for name in ("a", "b", "c"):
            self.worktree(self.root, name)
        with mock.patch.dict(PROGRAM, {"MAX_WORKTREES": 2}):
            rows, is_partial = self.rows()
        self.assertEqual(([row["name"] for row in rows], is_partial), (["a", "b"], True))
        self.assertEqual(PROGRAM["MAX_WORKTREES"], 50)

    def test_rows_past_the_time_it_may_take_are_listed_without_their_state(self):
        for name in ("a", "b", "c"):
            self.session(self.worktree(self.root, name))
        now = [0]

        def clock():
            now[0] += PROGRAM["DETAIL_BUDGET_S"] / 2
            return now[0]

        rows, is_partial = self.rows(clock=clock)
        self.assertEqual([(row["name"], row["changes"], row["session"]) for row in rows], [("a", 0, KEY), ("b", 0, KEY), ("c", None, None)])
        self.assertTrue(is_partial)

    def test_a_folder_in_no_repository_has_an_empty_list(self):
        self.assertEqual(self.rows(self.scratch), ([], False))

    def test_the_clis_listed_worktrees_get_a_link_git_on_windows_can_follow(self):
        kept = self.worktree(self.root, "kept")
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "-b", "outside", outside)
        self.write(kept, "new.txt")
        rows, _ = self.rows(has_detail=False)
        self.assertEqual([row["name"] for row in rows], ["kept"])
        with open(os.path.join(kept, ".git"), encoding="utf-8") as file:
            self.assertEqual(file.read(), "gitdir: ../../../.git/worktrees/kept\n")
        with open(os.path.join(outside, ".git"), encoding="utf-8") as file:
            self.assertTrue(file.read().startswith(f"gitdir: {self.root}/"))
        self.assertEqual(self.rows()[0][0]["changes"], 1)


class StatusTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "fix-login")

    def status(self, path, folder=None, has_detail=True):
        answer = worktree_status(folder or self.root, path, has_detail)
        self.assertEqual((answer["type"], answer["path"]), ("worktree_status", path))
        return answer["worktree"]

    def test_a_directory_in_a_worktree_tells_the_worktree_and_its_work(self):
        self.write(self.tree, "README.md", "one\ntwo\n")
        self.write(self.tree, "src/new.txt")
        self.commit(self.tree, "one.txt")
        expected = {
            "path": self.tree,
            "name": "fix-login",
            "branch": "worktree-fix-login",
            "isManaged": True,
            "changes": 2,
            "insertions": 2,
            "deletions": 1,
            "ahead": 1,
        }
        self.assertEqual(self.status(self.tree), expected)
        self.assertEqual(self.status(os.path.join(self.tree, "src")), expected)
        os.makedirs(os.path.join(self.root, "src"))
        self.assertEqual(self.status(self.tree, os.path.join(self.root, "src")), expected)

    def test_the_folders_own_checkout_is_no_worktree_to_tell_of(self):
        os.makedirs(os.path.join(self.root, "src"))
        os.makedirs(os.path.join(self.tree, "src"))
        self.assertIsNone(self.status(self.root))
        self.assertIsNone(self.status(os.path.join(self.root, "src")))
        # A tab opened inside a worktree: that one is its own checkout.
        self.assertIsNone(self.status(self.tree, os.path.join(self.tree, "src")))
        other = self.worktree(self.root, "other")
        self.assertEqual(self.status(other, self.tree)["name"], "other")

    def test_a_worktree_the_cli_does_not_keep_is_told_by_its_folder(self):
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "--detach", outside)
        found = self.status(outside)
        self.assertEqual((found["path"], found["name"], found["branch"], found["isManaged"]), (outside, "outside", None, False))

    def test_another_repository_is_never_the_clis_for_this_folder(self):
        other = self.repository("other")
        tree = self.worktree(other, "fix-login")
        self.assertIsNone(self.status(other))
        found = self.status(tree)
        self.assertEqual((found["path"], found["name"], found["isManaged"]), (tree, "fix-login", False))
        # From a folder in no repository at all.
        self.assertIs(self.status(tree, self.scratch)["isManaged"], False)

    def test_a_directory_that_is_gone_or_in_no_repository_is_none(self):
        plain = os.path.join(self.scratch, "plain")
        os.makedirs(plain)
        for path in (plain, os.path.join(self.tree, "missing"), self.write(self.tree, "file")):
            self.assertIsNone(self.status(path), path)
        shutil.rmtree(self.tree)
        self.assertIsNone(self.status(self.tree))

    def test_a_path_that_is_not_one_is_refused(self):
        for bad in (None, 7, "", "relative", self.tree + "/", self.tree + "/../fix-login", "/" + "x" * 4096, self.tree + "\n"):
            with self.assertRaises(ValueError):
                worktree_status(self.root, bad, False)

    def test_without_detail_only_the_worktree_is_told_and_git_counts_nothing(self):
        self.write(self.tree, "new.txt")
        asked = []
        real = PROGRAM["run_git"]

        def git(folder, arguments, *more):
            asked.append(arguments[0])
            return real(folder, arguments, *more)

        with mock.patch.dict(PROGRAM, {"run_git": git}):
            found = self.status(self.tree, has_detail=False)
        expected = {"path": self.tree, "name": "fix-login", "branch": "worktree-fix-login", "isManaged": True}
        self.assertEqual(found, {**expected, "changes": None, "insertions": None, "deletions": None, "ahead": None})
        self.assertEqual(asked, ["rev-parse", "rev-parse", "symbolic-ref"])
        self.assertEqual(self.status(self.tree)["changes"], 1)

    def test_reading_the_clis_worktree_leaves_it_a_link_git_on_windows_can_follow(self):
        self.write(self.tree, "new.txt")
        self.status(self.tree, has_detail=False)
        with open(os.path.join(self.tree, ".git"), encoding="utf-8") as file:
            self.assertEqual(file.read(), "gitdir: ../../../.git/worktrees/fix-login\n")
        self.assertEqual(self.git(self.tree, "status", "--porcelain"), "?? new.txt")
        self.assertEqual(self.status(self.tree)["changes"], 1)
        # A worktree the CLI does not keep is told of, and never changed.
        outside = os.path.join(self.scratch, "outside")
        self.git(self.root, "worktree", "add", "--quiet", "--detach", outside)
        self.status(outside)
        with open(os.path.join(outside, ".git"), encoding="utf-8") as file:
            self.assertTrue(file.read().startswith(f"gitdir: {self.root}/"))


class SessionFolderTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.tree = self.worktree(self.root, "fix-login")

    def test_a_session_of_the_folder_is_found_without_asking_git(self):
        self.session(self.root)
        with standing_in(self.root), mock.patch.dict(PROGRAM, {"find_repository": None}):
            self.assertEqual(session_folder(KEY), project_folder(self.root))

    def test_a_session_of_a_worktree_is_found_under_the_worktrees_path(self):
        self.session(self.tree)
        self.session(os.path.join(self.tree, "packages", "web"), OTHER)
        os.makedirs(os.path.join(self.root, "src"))
        for folder in (self.root, os.path.join(self.root, "src")):
            with standing_in(folder):
                self.assertEqual(session_folder(KEY), project_folder(self.tree))
                self.assertEqual(session_folder(OTHER), project_folder(os.path.join(self.tree, "packages", "web")))
                # Unknown everywhere: the folder's own, where the read then fails as it always did.
                self.assertEqual(session_folder("cccccccc-2222-4333-8444-555555555555"), project_folder(folder))

    def test_only_real_folders_and_files_count(self):
        elsewhere = os.path.join(self.scratch, "elsewhere")
        target = self.write(elsewhere, f"{KEY}.jsonl")
        os.makedirs(os.path.dirname(project_folder(self.tree)))
        os.symlink(elsewhere, project_folder(self.tree))
        other = project_folder(os.path.join(self.root, ".claude", "worktrees", "other"))
        os.makedirs(other)
        os.symlink(target, os.path.join(other, f"{KEY}.jsonl"))
        with standing_in(self.root):
            self.assertEqual(session_folder(KEY), project_folder(self.root))

    def test_only_this_repositorys_worktrees_are_looked_in(self):
        other = self.repository("other")
        self.session(self.worktree(other, "fix-login"))
        with standing_in(self.root):
            self.assertEqual(session_folder(KEY), project_folder(self.root))
        with standing_in(other):
            self.assertEqual(session_folder(KEY), project_folder(os.path.join(other, ".claude", "worktrees", "fix-login")))

    def test_what_is_no_session_id_or_no_repository_stays_with_the_folder(self):
        self.session(self.tree)
        with standing_in(self.root):
            for bad in ("../../etc/passwd", "", f"{KEY}/../{KEY}", "x" * 36):
                self.assertEqual(session_folder(bad), project_folder(self.root), bad)
            empty = os.path.join(self.scratch, "bin")
            os.makedirs(empty)
            with mock.patch.dict(os.environ, {"PATH": empty}):
                self.assertEqual(session_folder(KEY), project_folder(self.root))
            with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (None, b"")}):
                self.assertEqual(session_folder(KEY), project_folder(self.root))
        with standing_in(self.scratch):
            self.assertEqual(session_folder(KEY), project_folder(self.scratch))

    def test_a_claimed_session_is_found_in_the_folder_or_a_worktree(self):
        is_claimed = PROGRAM["is_claimed"]
        with standing_in(self.root):
            self.assertFalse(is_claimed(KEY))
            self.session(self.tree)
            self.assertTrue(is_claimed(KEY))
            self.session(self.root, OTHER)
            self.assertTrue(is_claimed(OTHER))
            for bad in (None, 7, "", "../x", "x" * 36, f"{KEY}/../{KEY}"):
                self.assertFalse(is_claimed(bad), bad)

    def test_history_reads_and_copies_a_worktrees_session_where_it_is(self):
        self.session(self.tree, prompt="in the worktree")
        sent = []
        with standing_in(self.root):
            PROGRAM["history_slots"].acquire()
            PROGRAM["answer_history"](sent.append, {"type": "read_session", "requestId": "r-1", "id": KEY})
            PROGRAM["history_slots"].acquire()
            PROGRAM["answer_history"](sent.append, {"type": "copy_session", "requestId": "r-2", "id": KEY, "mode": "all"})
        self.assertEqual([message["type"] for message in sent], ["history_chunk", "history_end", "session_copied"])
        self.assertEqual(sent[0]["items"][0]["text"], "in the worktree")
        self.assertEqual(sorted(os.listdir(project_folder(self.tree))), sorted([f"{KEY}.jsonl", f"{sent[2]['id']}.jsonl"]))
        self.assertFalse(os.path.exists(project_folder(self.root)))


class DispatchTest(ScratchCase):
    def setUp(self):
        super().setUp()
        self.root = self.repository()
        self.answers = queue.Queue()

    def ask(self, command, is_plugin_alive=lambda: False, plugin=(None, None)):
        PROGRAM["start_worktree"](self.answers.put, command, is_plugin_alive, lambda: plugin)

    def answer(self):
        return self.answers.get(timeout=30)

    def test_each_command_is_answered_under_its_request(self):
        tree = self.worktree(self.root, "x")
        with standing_in(self.root):
            for kind, extra in (
                ("repo_info", {}),
                ("list_worktrees", {"detail": True}),
                ("worktree_status", {"path": tree, "detail": True}),
                ("worktree_ignore", {}),
                ("worktree_release", {"path": tree, "wait": False}),
                ("worktree_remove", {"path": tree, "force": False, "wait": False}),
            ):
                self.ask({"type": kind, "requestId": f"w-{kind.replace('_', '-')}", **extra})
                answer = self.answer()
                self.assertEqual(answer["requestId"], f"w-{kind.replace('_', '-')}")
                json.dumps(answer, ensure_ascii=False).encode()
                with self.subTest(kind):
                    self.assertEqual(
                        {key: value for key, value in answer.items() if key in ("type", "state", "ok", "reason", "isPartial")},
                        {
                            "repo_info": {"type": "repo_info", "state": "ready"},
                            "list_worktrees": {"type": "worktree_list", "isPartial": False},
                            "worktree_status": {"type": "worktree_status"},
                            "worktree_ignore": {"type": "worktree_ignored", "ok": True},
                            "worktree_release": {"type": "worktree_released", "ok": True},
                            "worktree_remove": {"type": "worktree_removed", "ok": True, "reason": ""},
                        }[kind],
                    )
        self.assertFalse(os.path.exists(tree))
        self.assertTrue(self.answers.empty())

    def test_a_removal_and_a_release_are_seen_through_when_the_channel_closes(self):
        made, real = [], threading.Thread

        def thread(*arguments, daemon=None, **options):
            made.append(daemon)
            return real(*arguments, daemon=daemon, **options)

        with standing_in(self.root), mock.patch.object(threading, "Thread", thread):
            for kind in ("repo_info", "worktree_release", "worktree_remove", "list_worktrees"):
                self.ask({"type": kind, "requestId": "w-1", "path": "/nowhere"})
                self.answer()
        self.assertEqual(made, [True, False, False, True])

    def test_a_request_without_a_proper_id_gets_no_answer(self):
        with standing_in(self.root):
            for bad in ("../x", "", "W-1", "w 1", "x" * 41, 7, None, ["w-1"]):
                self.ask({"type": "repo_info", "requestId": bad})
            self.ask({"type": "repo_info"})
            self.ask({"type": "repo_info", "requestId": "w-1"})
            self.assertEqual(self.answer()["requestId"], "w-1")
        self.assertTrue(self.answers.empty())

    def test_only_a_plain_true_turns_an_option_on(self):
        tree = self.worktree(self.root, "x")
        self.write(tree, "new.txt")
        seen = []

        def note(folder, has_detail, *more):
            seen.append(has_detail)
            return {"type": "worktree_list", "isPartial": False, "worktrees": []}

        with standing_in(self.root):
            with mock.patch.dict(PROGRAM, {"list_worktrees": note}):
                for detail in (True, "true", 1, None, False):
                    self.ask({"type": "list_worktrees", "requestId": "w-1", "detail": detail})
                    self.answer()
            for force in ("true", 1, ["yes"]):
                self.ask({"type": "worktree_remove", "requestId": "w-2", "path": tree, "force": force, "wait": "true"})
                self.assertEqual(self.answer()["reason"], "dirty")
        self.assertEqual(seen, [True, False, False, False, False])
        self.assertTrue(os.path.isdir(tree))

    def test_a_command_that_cannot_be_run_fails_without_a_word_of_why(self):
        def broken(folder):
            raise RuntimeError(f"secret {folder}")

        with standing_in(self.root):
            with mock.patch.dict(PROGRAM, {"repo_info": broken}):
                self.ask({"type": "repo_info", "requestId": "w-1"})
                self.assertEqual(self.answer(), {"type": "worktree_failed", "requestId": "w-1"})
            with mock.patch.dict(PROGRAM, {"run_git": lambda folder, arguments: (None, b"")}):
                self.ask({"type": "repo_info", "requestId": "w-2"})
                self.assertEqual(self.answer(), {"type": "worktree_failed", "requestId": "w-2"})
            for command in ({"type": "worktree_status", "path": "relative"}, {"type": "worktree_status"}, {"type": "else"}):
                self.ask({**command, "requestId": "w-3"})
                self.assertEqual(self.answer(), {"type": "worktree_failed", "requestId": "w-3"})
            # Nothing is left held after a failure.
            self.ask({"type": "repo_info", "requestId": "w-4"})
            self.assertEqual(self.answer()["state"], "ready")

    def test_two_run_at_a_time_and_the_rest_wait_their_turn(self):
        running, release = threading.Semaphore(0), threading.Event()
        peak, lock = [0, 0], threading.Lock()

        def slow(folder):
            with lock:
                peak[0] += 1
                peak[1] = max(peak)
            running.release()
            release.wait(30)
            with lock:
                peak[0] -= 1
            return {"type": "repo_info", "state": "ready"}

        waiting = PROGRAM["MAX_WORKTREE_QUEUE"]
        # Each lane runs and keeps its own: these all wait in the one that tells where a tab is.
        with standing_in(self.root), mock.patch.dict(PROGRAM, {"repo_info": slow}):
            for index in range(2 + waiting):
                self.ask({"type": "repo_info", "requestId": f"w-{index}"})
            self.assertTrue(running.acquire(timeout=30) and running.acquire(timeout=30))
            self.assertFalse(running.acquire(timeout=0.3))
            # One more than may wait: it is told at once.
            self.ask({"type": "repo_info", "requestId": "w-over"})
            self.assertEqual(self.answer(), {"type": "worktree_failed", "requestId": "w-over"})
            release.set()
            answers = [self.answer() for _ in range(2 + waiting)]
        self.assertEqual(sorted(answer["requestId"] for answer in answers), sorted(f"w-{index}" for index in range(2 + waiting)))
        self.assertEqual({answer["type"] for answer in answers}, {"repo_info"})
        self.assertEqual(peak, [0, 2])

    def test_what_tells_a_tab_where_it_is_never_waits_behind_counting_or_removing(self):
        tree = self.worktree(self.root, "x")
        release, counting = threading.Event(), threading.Semaphore(0)

        def slow(*arguments):
            counting.release()
            release.wait(30)
            return {"type": "worktree_status", "path": tree, "worktree": None}

        def held(*arguments):
            counting.release()
            release.wait(30)
            return {"type": "worktree_released", "ok": True}

        stuck = {"worktree_status": slow, "list_worktrees": slow, "release_worktree": held, "remove_worktree": held}
        with standing_in(self.root), mock.patch.dict(PROGRAM, stuck):
            self.ask({"type": "worktree_status", "requestId": "w-a", "path": tree, "detail": True})
            self.ask({"type": "list_worktrees", "requestId": "w-b", "detail": True})
            self.ask({"type": "worktree_release", "requestId": "w-c", "path": tree, "wait": True})
            self.ask({"type": "worktree_remove", "requestId": "w-d", "path": tree, "wait": True})
            for _ in range(4):
                self.assertTrue(counting.acquire(timeout=30))
            self.ask({"type": "repo_info", "requestId": "w-e"})
            self.assertEqual(self.answer()["requestId"], "w-e")
            release.set()
            self.assertEqual({self.answer()["requestId"] for _ in range(4)}, {"w-a", "w-b", "w-c", "w-d"})
        with standing_in(self.root):
            self.ask({"type": "worktree_status", "requestId": "w-f", "path": tree})
            self.assertEqual(self.answer()["worktree"]["changes"], None)

    def test_git_answers_within_the_budget_but_a_removal_or_release_keeps_its_own_limits(self):
        seen = {}

        def note(kind):
            def answer(*arguments):
                seen[kind] = PROGRAM["git_deadline"].at
                return {"type": "repo_info" if kind == "repo_info" else "worktree_released", "ok": True}

            return answer

        lanes = PROGRAM["lane_of"]
        with standing_in(self.root), mock.patch.dict(PROGRAM, {"repo_info": note("repo_info"), "release_worktree": note("release")}):
            started = PROGRAM["time"].monotonic()
            self.ask({"type": "repo_info", "requestId": "w-1"})
            self.answer()
            self.ask({"type": "worktree_release", "requestId": "w-2", "path": "/nowhere"})
            self.answer()
        self.assertAlmostEqual(seen["repo_info"] - started, PROGRAM["COMMAND_BUDGET_S"], delta=5)
        self.assertIsNone(seen["release"])
        self.assertLess(PROGRAM["COMMAND_BUDGET_S"], 30)
        self.assertEqual(
            [lanes(command) for command in (
                {"type": "repo_info"},
                {"type": "list_worktrees", "detail": False},
                {"type": "list_worktrees", "detail": True},
                {"type": "worktree_status", "detail": "true"},
                {"type": "worktree_status", "detail": True},
                {"type": "worktree_ignore", "detail": True},
                {"type": "worktree_remove"},
                {"type": "worktree_release"},
            )],
            ["quick", "quick", "detail", "quick", "detail", "quick", "change", "change"],
        )

    def test_a_command_that_waited_too_long_for_its_turn_fails(self):
        release = threading.Event()

        def slow(folder):
            release.wait(30)
            return {"type": "repo_info", "state": "ready"}

        with standing_in(self.root), mock.patch.dict(PROGRAM, {"repo_info": slow, "QUEUE_TIMEOUT_S": 0.2}):
            for index in range(3):
                self.ask({"type": "repo_info", "requestId": f"w-{index}"})
            self.assertEqual(self.answer(), {"type": "worktree_failed", "requestId": "w-2"})
            release.set()
            self.assertEqual({self.answer()["requestId"], self.answer()["requestId"]}, {"w-0", "w-1"})


if __name__ == "__main__":
    unittest.main()
