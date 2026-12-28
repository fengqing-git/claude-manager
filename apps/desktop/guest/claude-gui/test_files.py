"""Checks files.py, the files the chat view's `@` list offers, on scratch folders with real git,
and what bridge.py passes on to the plugin of the commands that wait on the terminal or switch a
mode. Run: python3 -I test_files.py
"""

import base64
import contextlib
import json
import os
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102


def refuse_root(arguments):
    raise AssertionError("a test reached the real sudo")


PROGRAM["run_as_root"] = refuse_root
start_file_list = PROGRAM["start_file_list"]
listed_files = PROGRAM["listed_files"]
walk_files = PROGRAM["walk_files"]
with_folders = PROGRAM["with_folders"]
best_files = PROGRAM["best_files"]
checked_forward = PROGRAM["checked_forward"]
TOKEN = "7" * 64
FAILED = {"type": "files_failed", "requestId": "f-1"}


@contextlib.contextmanager
def standing_in(folder):
    """The bridge lists for the folder it was started in."""
    previous = os.getcwd()
    os.chdir(folder)
    try:
        yield
    finally:
        os.chdir(previous)


def paths(answer):
    return [entry["path"] for entry in answer["entries"]]


def ranked(files, query, limit=50):
    return [entry["path"] for entry in best_files(with_folders(files), query, limit)]


class FileCase(ScratchCase):
    def setUp(self):
        super().setUp()
        PROGRAM["file_cache"].clear()
        self.addCleanup(PROGRAM["file_cache"].clear)

    def listing(self, **fields):
        """What the app hears back for one `list_files`, asked for at most 50 entries."""
        answers = queue.Queue()
        start_file_list(answers.put, {"type": "list_files", "requestId": "f-1", "query": "", "limit": 50, **fields})
        return answers.get(timeout=20)

    def listed(self, **fields):
        answer = self.listing(**fields)
        self.assertEqual((answer["type"], answer["requestId"]), ("files", "f-1"), answer)
        return answer

    def plain(self, *files):
        """A folder in no repository, holding `files`."""
        folder = os.path.join(self.scratch, "plain")
        os.makedirs(folder, exist_ok=True)
        for name in files:
            self.write(folder, name)
        return folder


class RepositoryTest(FileCase):
    def test_tracked_and_untracked_files_are_listed_and_ignored_ones_are_not(self):
        root = self.repository()
        self.commit(root, ".gitignore", "build/\n*.log\n")
        self.commit(root, "src/auth.rs")
        for name in ("notes/todo.md", "build/out.bin", "debug.log"):
            self.write(root, name)
        with standing_in(root):
            answer = self.listed()
        self.assertEqual(paths(answer), ["src/", "notes/", "README.md", ".gitignore", "src/auth.rs", "notes/todo.md"])
        self.assertEqual([entry["isDir"] for entry in answer["entries"]], [True, True, False, False, False, False])
        self.assertIs(answer["isPartial"], False)

    def test_a_subfolder_as_root_is_listed_relative_to_itself(self):
        root = self.repository()
        self.commit(root, "src/auth.rs")
        self.commit(root, "src/auth/token.rs")
        self.write(root, "src/new.rs")
        src = os.path.join(root, "src")
        with standing_in(root):
            given = self.listed(root=src)
        with standing_in(src):
            own = self.listed()
        expected = ["auth/", "new.rs", "auth.rs", "auth/token.rs"]
        self.assertEqual((paths(given), paths(own)), (expected, expected))

    def test_a_link_is_listed_by_its_name_and_never_entered(self):
        root = self.repository()
        outside = self.plain("secret.txt")
        os.symlink(outside, os.path.join(root, "elsewhere"))
        with standing_in(root):
            answer = self.listed()
        self.assertIn({"path": "elsewhere", "isDir": False}, answer["entries"])
        self.assertEqual([path for path in paths(answer) if path.startswith("elsewhere")], ["elsewhere"])

    def test_names_that_are_no_plain_text_are_skipped(self):
        root = self.repository()
        for name in ("bad\nname.txt", "tab\there.txt", "src/bell\x07.rs", "src/ok.rs"):
            self.write(root, name)
        try:
            os.close(os.open(os.path.join(os.fsencode(root), b"caf\xe9.txt"), os.O_WRONLY | os.O_CREAT, 0o600))
        except OSError:
            pass  # A file system that takes only UTF-8 names refuses it.
        with standing_in(root):
            answer = self.listed()
        self.assertEqual(sorted(paths(answer)), ["README.md", "src/", "src/ok.rs"])

    def test_a_list_cut_short_by_the_output_cap_is_partial_and_keeps_no_half_name(self):
        root = self.repository()
        names = [f"file-{index:02}.txt" for index in range(10)]
        for name in names:
            self.write(root, name)
        with standing_in(root), mock.patch.dict(PROGRAM, {"MAX_LS_FILES_OUTPUT": 50}):
            answer = self.listed()
        self.assertIs(answer["isPartial"], True)
        self.assertTrue(paths(answer))
        self.assertLessEqual(set(paths(answer)), {"README.md", *names})

    def test_a_list_past_50000_files_is_cut(self):
        root = self.repository()
        for index in range(5):
            self.write(root, f"more-{index}.txt")
        self.assertEqual(PROGRAM["MAX_FILES_LISTED"], 50000)
        with standing_in(root), mock.patch.dict(PROGRAM, {"MAX_FILES_LISTED": 3}):
            answer = self.listed()
        self.assertEqual((len(answer["entries"]), answer["isPartial"]), (3, True))

    def test_the_list_is_kept_five_seconds_and_the_cache_answers_without_git(self):
        root = self.repository()
        real = PROGRAM["run_git"]
        runs = []

        def git(*arguments):
            runs.append(arguments[1])
            return real(*arguments)

        now = [100.0]
        clock = lambda: now[0]  # noqa: E731
        with mock.patch.dict(PROGRAM, {"run_git": git}):
            first, _ = listed_files(root, clock)
            self.write(root, "late.txt")
            now[0] += 4.9
            second, _ = listed_files(root, clock)
            now[0] += 0.2
            third, _ = listed_files(root, clock)
        self.assertEqual(len(runs), 2)
        self.assertIs(second, first)
        self.assertEqual(sorted(entry[0] for entry in third), ["README.md", "late.txt"])
        # A list past its time is not kept once another is made.
        other = self.plain("b.txt")
        now[0] += 6
        listed_files(other, clock)
        self.assertEqual(list(PROGRAM["file_cache"]), [other])

    def test_a_git_that_fails_or_is_missing_leaves_the_walk(self):
        root = self.repository()
        self.commit(root, ".gitignore", "*.log\n")
        self.write(root, "debug.log")

        def missing(*arguments):
            raise PROGRAM["NoGit"]("git is not installed")

        for git in (lambda *arguments: (None, b""), lambda *arguments: (128, b""), missing):
            PROGRAM["file_cache"].clear()
            with standing_in(root), mock.patch.dict(PROGRAM, {"run_git": git}):
                answer = self.listed()
            # The walk knows no ignore rules, and skips the repository's own folder.
            self.assertEqual(sorted(paths(answer)), [".gitignore", "README.md", "debug.log"])


class WalkTest(FileCase):
    def test_a_folder_in_no_repository_is_walked_past_the_usual_heavy_folders(self):
        heavy = [f"{name}/inside.txt" for name in PROGRAM["WALK_SKIPPED"]]
        folder = self.plain("a.txt", "src/main.rs", "deep/er/file.md", *heavy)
        os.makedirs(os.path.join(folder, "empty"))
        with standing_in(folder):
            answer = self.listed()
        self.assertEqual(paths(answer), ["src/", "a.txt", "deep/", "deep/er/", "src/main.rs", "deep/er/file.md"])
        skipped = [".cache", ".git", ".venv", "__pycache__", "node_modules", "target", "venv"]
        self.assertEqual(sorted(PROGRAM["WALK_SKIPPED"]), skipped)

    def test_the_walk_stops_at_50000_files(self):
        folder = self.plain(*(f"f{index}.txt" for index in range(8)))
        with mock.patch.dict(PROGRAM, {"MAX_FILES_LISTED": 5}):
            files, is_cut = walk_files(folder)
        self.assertEqual((len(files), is_cut), (5, True))
        files, is_cut = walk_files(folder)
        self.assertEqual((len(files), is_cut), (8, False))

    def test_the_walk_stops_after_two_seconds(self):
        folder = self.plain(*(f"f{index}.txt" for index in range(8)))
        now = [0.0]

        def clock():
            now[0] += 0.5
            return now[0]

        self.assertEqual(PROGRAM["FILE_WALK_S"], 2)
        files, is_cut = walk_files(folder, clock)
        self.assertTrue(is_cut)
        self.assertLess(len(files), 8)

    def test_a_link_to_a_folder_outside_is_listed_as_a_name_and_never_entered(self):
        outside = os.path.join(self.scratch, "outside")
        self.write(outside, "secret.txt")
        folder = self.plain("a.txt")
        os.symlink(outside, os.path.join(folder, "elsewhere"))
        os.symlink(os.path.join(outside, "secret.txt"), os.path.join(folder, "secret-link"))
        with standing_in(folder):
            answer = self.listed()
        self.assertEqual(paths(answer), ["a.txt", "elsewhere", "secret-link"])
        self.assertFalse(any(entry["isDir"] for entry in answer["entries"]))

    def test_a_link_loop_ends(self):
        folder = self.plain("a.txt")
        os.symlink(folder, os.path.join(folder, "loop"))
        os.symlink("two", os.path.join(folder, "one"))
        os.symlink("one", os.path.join(folder, "two"))
        files, is_cut = walk_files(folder)
        self.assertEqual((sorted(files), is_cut), (["a.txt", "loop", "one", "two"], False))

    def test_a_folder_that_became_a_link_is_never_opened(self):
        # The walk tells folders from links as it lists; one swapped for a link since is not followed.
        outside = os.path.join(self.scratch, "outside")
        self.write(outside, "secret.txt")
        folder = self.plain("a.txt")
        os.symlink(outside, os.path.join(folder, "swapped"))
        descriptor = os.open(folder, os.O_RDONLY | os.O_DIRECTORY)
        try:
            with self.assertRaises(OSError):
                PROGRAM["open_folder"]("swapped", descriptor)
        finally:
            os.close(descriptor)
        with self.assertRaises(OSError):
            PROGRAM["open_folder"](os.path.join(folder, "swapped"))

    def test_names_with_a_newline_or_another_control_character_are_skipped(self):
        folder = self.plain("bad\nname.txt", "bad\ndir/inside.txt", "bell\x07.txt", "ok/fine.txt")
        files, _ = walk_files(folder)
        self.assertEqual(files, ["ok/fine.txt"])

    def test_paths_past_1024_characters_are_skipped(self):
        folder = self.plain("short.txt", "longer/than/twenty/characters.txt")
        self.assertEqual(PROGRAM["MAX_FILE_PATH"], 1024)
        with mock.patch.dict(PROGRAM, {"MAX_FILE_PATH": 20}):
            files, _ = walk_files(folder)
            entries = with_folders(["short.txt", "x" * 21])
        self.assertEqual(files, ["short.txt"])
        self.assertEqual([entry[0] for entry in entries], ["short.txt"])


class RootTest(FileCase):
    def test_the_bridges_folder_and_any_folder_inside_it_are_listed(self):
        folder = self.plain("a.txt", "src/main.rs")
        with standing_in(folder):
            for root in (None, folder, os.path.join(folder, "src"), folder + "/", os.path.join(folder, ".", "src")):
                self.listed(root=root)

    def test_a_root_outside_the_bridges_folder_a_file_or_a_way_out_is_refused(self):
        folder = self.plain("a.txt", "src/main.rs")
        other = os.path.join(self.scratch, "other")
        self.write(other, "b.txt")
        os.symlink(other, os.path.join(folder, "out"))
        refused = [
            other,
            self.scratch,
            "/",
            os.path.join(folder, "a.txt"),
            os.path.join(folder, "missing"),
            os.path.join(folder, "src", ".."),
            os.path.join(folder, "..", "plain"),
            os.path.join(folder, "out"),
        ]
        with standing_in(folder):
            for root in refused:
                self.assertEqual(self.listing(root=root), FAILED, root)

    def test_a_managed_worktree_of_the_bridges_repository_is_listed(self):
        root = self.repository()
        self.commit(root, "packages/web/index.ts")
        tree = self.worktree(root, "x")
        stray = os.path.join(self.scratch, "stray")
        self.git(root, "worktree", "add", "--quiet", "-b", "stray", stray)
        other = self.repository("other")
        foreign = self.worktree(other, "y")
        bare = os.path.join(root, ".claude", "worktrees", "plain")
        os.makedirs(bare)
        with standing_in(os.path.join(root, "packages", "web")):
            self.assertEqual(paths(self.listed(root=os.path.join(tree, "packages", "web"))), ["index.ts"])
            self.assertIn("packages/web/index.ts", paths(self.listed(root=tree)))
            for refused in (stray, foreign, bare, root):
                self.assertEqual(self.listing(root=refused), FAILED, refused)


class RankTest(unittest.TestCase):
    def test_each_rank_in_its_turn(self):
        files = ["readme.md", "a/u/t/h.txt", "my-auth/readme.md", "lib/oauth.rs", "lib/authz.rs", "authors.txt"]
        expected = ["authors.txt", "lib/authz.rs", "my-auth/", "lib/oauth.rs", "my-auth/readme.md", "a/u/t/h.txt"]
        self.assertEqual(ranked(files, "auth"), expected)
        self.assertEqual(ranked([name.upper() for name in files], "aUtH"), [name.upper() for name in expected])

    def test_a_tie_goes_to_fewer_segments_then_the_shorter_path_then_the_path(self):
        files = ["c/d/e.txt", "b/a.txt", "zz.txt", "b.txt", "a.txt"]
        expected = ["b/", "c/", "a.txt", "b.txt", "zz.txt", "c/d/", "b/a.txt", "c/d/e.txt"]
        self.assertEqual(ranked(files, ""), expected)

    def test_a_folder_is_matched_by_its_name_and_ends_in_a_slash(self):
        files = ["src/auth/token.rs", "src/main.rs"]
        self.assertEqual(ranked(files, "src/"), ["src/", "src/auth/", "src/main.rs", "src/auth/token.rs"])
        self.assertEqual(ranked(files, "aut"), ["src/auth/", "src/auth/token.rs"])

    def test_the_limit_takes_the_best_and_nothing_matches_what_is_not_there(self):
        files = ["c/d/e.txt", "b/a.txt", "zz.txt", "b.txt", "a.txt"]
        self.assertEqual(ranked(files, "", 2), ["b/", "c/"])
        self.assertEqual(ranked(files, "qq"), [])

    def test_a_folder_git_lists_with_its_slash_is_one_folder(self):
        # An untracked repository inside the folder, which git lists as the folder alone.
        entries = with_folders(["vendor/lib/", "vendor/lib/", "vendor/x.rs"])
        expected = [("vendor/lib/", True), ("vendor/", True), ("vendor/x.rs", False)]
        self.assertEqual([(entry[0], entry[1]) for entry in entries], expected)


class RequestTest(FileCase):
    def answers(self, command):
        sent = []
        start_file_list(sent.append, {"type": "list_files", **command})
        return sent

    def test_each_field_out_of_its_bounds_answers_files_failed(self):
        folder = self.plain("a.txt")
        good = {"requestId": "f-1", "query": "", "limit": 12}
        bad = [
            {"query": "q" * 201},
            {"query": None},
            {"query": 5},
            {"query": ["a"]},
            {"limit": 0},
            {"limit": 51},
            {"limit": -1},
            {"limit": "12"},
            {"limit": 12.0},
            {"limit": True},
            {"limit": None},
            {"root": "relative/path"},
            {"root": "/" + "a" * 4096},
            {"root": "/bad\x00root"},
            {"root": "/bad\nroot"},
            {"root": "/x/../y"},
            {"root": 7},
        ]
        with standing_in(folder):
            for change in bad:
                self.assertEqual(self.answers({**good, **change}), [FAILED], change)
            self.assertEqual(self.answers({"requestId": "f-1", "limit": 12}), [FAILED])
            # Just inside the bounds, an answer comes on its own thread.
            for change in ({"query": "q" * 200}, {"limit": 1}, {"limit": 50}, {"root": None}):
                self.assertEqual(self.listing(**{**good, **change})["type"], "files", change)

    def test_a_list_without_a_good_request_id_is_not_answered(self):
        for request in ("F-1", "", "a" * 41, "f 1", "f_1", 7, None):
            self.assertEqual(self.answers({"requestId": request, "query": "", "limit": 12}), [], request)
        self.assertEqual(self.answers({"query": ""}), [])

    def test_a_list_without_a_limit_gives_twelve(self):
        folder = self.plain(*(f"f{index:02}.txt" for index in range(20)))
        answers = queue.Queue()
        with standing_in(folder):
            start_file_list(answers.put, {"type": "list_files", "requestId": "f-2", "query": "f"})
            answer = answers.get(timeout=20)
        self.assertEqual(paths(answer), [f"f{index:02}.txt" for index in range(12)])


class ConcurrencyTest(FileCase):
    def test_a_third_list_while_two_run_fails_at_once(self):
        folder = self.plain("a.txt")
        entered, go = threading.Semaphore(0), threading.Event()

        def slow(real, clock=None):
            entered.release()
            go.wait(20)
            return [], False

        answers = queue.Queue()
        with standing_in(folder), mock.patch.dict(PROGRAM, {"listed_files": slow}):
            for request in ("f-1", "f-2"):
                start_file_list(answers.put, {"type": "list_files", "requestId": request, "query": ""})
            self.assertTrue(entered.acquire(timeout=20) and entered.acquire(timeout=20))
            third = []
            start_file_list(third.append, {"type": "list_files", "requestId": "f-3", "query": ""})
            self.assertEqual(third, [{"type": "files_failed", "requestId": "f-3"}])
            go.set()
            done = sorted(answers.get(timeout=20)["requestId"] for _ in range(2))
            self.assertEqual(done, ["f-1", "f-2"])
        # The slots are free again.
        with standing_in(folder):
            self.assertEqual(paths(self.listed()), ["a.txt"])

    def test_any_failure_answers_files_failed_and_names_no_path(self):
        folder = self.plain("a.txt")
        for error in (OSError("/home/someone/secret"), RuntimeError("boom"), MemoryError(), UnicodeError("x")):

            def failing(real, clock=None, error=error):
                raise error

            with standing_in(folder), mock.patch.dict(PROGRAM, {"listed_files": failing}):
                self.assertEqual(self.listing(), FAILED, error)


class ForwardTest(unittest.TestCase):
    GOOD = {
        "fill_prompt": {"requestId": "p-1", "text": "看 @src/auth.rs ", "mode": "replace"},
        "stop_task": {"requestId": "s-1", "task": "bash_7"},
        "set_fast": {"requestId": "m-1", "isOn": True},
        "set_output_style": {"requestId": "m-2", "name": "Diagrams first"},
        "switch_model": {"requestId": "m-4", "model": "claude-opus-4-8"},
        "switch_effort": {"requestId": "m-7", "level": "xhigh"},
        "reconnect_mcp": {"requestId": "c-1", "server": "claude.ai Gmail"},
    }
    BAD = {
        "fill_prompt": [
            {"text": ""},
            {"text": "x" * 400001},
            {"text": 5},
            {"text": None},
            {"text": ["a"]},
            {"mode": "insert"},
            {"mode": "Replace"},
            {"mode": None},
            {"mode": ["replace"]},
        ],
        "stop_task": [
            {"task": ""},
            {"task": "x" * 257},
            {"task": "a\nb"},
            {"task": "a\x00"},
            {"task": "a\x85"},
            {"task": 7},
            {"task": None},
        ],
        "set_fast": [{"isOn": "true"}, {"isOn": 1}, {"isOn": 0}, {"isOn": None}, {"isOn": [True]}],
        "set_output_style": [
            {"name": ""},
            {"name": "x" * 101},
            {"name": "a\tb"},
            {"name": "\x1b[31m"},
            {"name": 3},
            {"name": None},
        ],
        "switch_model": [
            {"model": ""},
            {"model": "x" * 101},
            {"model": "--dangerously-skip-permissions"},
            {"model": "-m"},
            {"model": "sonnet haiku"},
            {"model": "sonnet;rm"},
            {"model": "sonnet\n"},
            {"model": "sonnet\x1b"},
            {"model": 4},
            {"model": None},
        ],
        "switch_effort": [
            {"level": ""},
            {"level": "auto"},
            {"level": "ultracode"},
            {"level": "ultracode on"},
            {"level": "High"},
            {"level": "high "},
            {"level": "high\n"},
            {"level": "--max"},
            {"level": "2x"},
            {"level": "x" * 21},
            {"level": 3},
            {"level": None},
            {"level": ["max"]},
        ],
        "reconnect_mcp": [
            {"server": ""},
            {"server": "x" * 201},
            {"server": "notes\nenable all"},
            {"server": "notes\x1b"},
            {"server": "a\x85"},
            {"server": 3},
            {"server": None},
            {"server": ["notes"]},
        ],
    }
    REQUESTS = ["", "P-1", "p_1", "p 1", "a" * 41, 5, None, ["p-1"]]

    def test_a_good_command_carries_its_named_fields_alone(self):
        for kind, fields in self.GOOD.items():
            noisy = {"type": kind, **fields, "asUser": False, "submit": True, "args": "--danger"}
            self.assertEqual(checked_forward(noisy), {"type": kind, **fields}, kind)
        appended = {"type": "fill_prompt", "requestId": "p-2", "text": "x" * 400000, "mode": "append"}
        self.assertEqual(checked_forward(appended), appended)
        edges = [
            {"type": "stop_task", "requestId": "a" * 40, "task": "t" * 256},
            {"type": "set_fast", "requestId": "0-z", "isOn": False},
            {"type": "set_output_style", "requestId": "s", "name": "n" * 100},
            {"type": "fill_prompt", "requestId": "p-3", "text": "x", "mode": "replace"},
            {"type": "switch_model", "requestId": "m-5", "model": "claude-sonnet-5-5[1m]"},
            {"type": "switch_model", "requestId": "m-6", "model": "s" * 100},
            {"type": "switch_effort", "requestId": "m-8", "level": "low"},
            {"type": "switch_effort", "requestId": "m-9", "level": "max"},
            # Levels that came out after this app.
            {"type": "switch_effort", "requestId": "m-10", "level": "ultra"},
            {"type": "switch_effort", "requestId": "m-11", "level": "extra-high_2"},
            {"type": "switch_effort", "requestId": "m-12", "level": "x" * 20},
            {"type": "reconnect_mcp", "requestId": "c-2", "server": "s" * 200},
            {"type": "reconnect_mcp", "requestId": "c-3", "server": "all"},
        ]
        for command in edges:
            self.assertEqual(checked_forward(dict(command)), command)

    def test_a_command_with_any_bad_field_is_dropped(self):
        for kind, changes in self.BAD.items():
            good = {"type": kind, **self.GOOD[kind]}
            for change in changes:
                self.assertIsNone(checked_forward({**good, **change}), (kind, change))
            for field in self.GOOD[kind]:
                missing = {name: value for name, value in good.items() if name != field}
                self.assertIsNone(checked_forward(missing), (kind, field))
            for request in self.REQUESTS:
                self.assertIsNone(checked_forward({**good, "requestId": request}), (kind, request))

    def test_a_fill_over_given_words_carries_them_or_is_dropped(self):
        fill = {"type": "fill_prompt", "requestId": "p-4", "text": "Fix it", "mode": "replace"}
        self.assertEqual(checked_forward({**fill, "over": "Fix it"}), {**fill, "over": "Fix it"})
        for over in (None, "", 7, ["Fix it"], "x" * 400001):
            self.assertIsNone(checked_forward({**fill, "over": over}), over)
        pasted = {**fill, "over": "Fix it", "isPasted": True}
        self.assertEqual(checked_forward(pasted), pasted)
        for told in (False, None, 1, "yes"):
            self.assertEqual(checked_forward({**fill, "isPasted": told}), fill, told)

    def test_an_abort_carries_at_most_a_short_note(self):
        told = {"type": "abort", "note": "n" * 1000}
        self.assertEqual(checked_forward(told), told)
        for note in (None, "", 7, "n" * 1001):
            self.assertEqual(checked_forward({"type": "abort", "note": note}), {"type": "abort"}, note)

    def test_the_apps_own_words_carry_nothing_else_or_are_dropped(self):
        told = {"type": "own_words", "text": "[Crew] done"}
        self.assertEqual(checked_forward({**told, "note": "x"}), told)
        for text in (None, "", 7, "x" * 400001):
            self.assertIsNone(checked_forward({"type": "own_words", "text": text}), text)

    def test_read_modes_carries_nothing_but_its_type(self):
        self.assertEqual(checked_forward({"type": "read_modes", "requestId": "x", "all": True}), {"type": "read_modes"})

    def test_read_mcp_is_never_forwarded_as_it_came(self):
        # The bridge hands the plugin its own `read_mcp`, with what the configuration names.
        self.assertNotIn("read_mcp", PROGRAM["FORWARDED_COMMANDS"])

    def test_the_commands_from_before_go_as_they_came(self):
        submit = {"type": "submit", "text": "hi", "extra": 1}
        self.assertIs(checked_forward(submit), submit)
        for kind in (
            "fill_prompt",
            "stop_task",
            "set_fast",
            "set_output_style",
            "read_modes",
            "switch_model",
            "switch_effort",
        ):
            self.assertIn(kind, PROGRAM["FORWARDED_COMMANDS"])
        # The per-request rewrites are gone: the plugin switches with `/model` and `/effort`.
        self.assertNotIn("set_model", PROGRAM["FORWARDED_COMMANDS"])
        self.assertNotIn("set_effort", PROGRAM["FORWARDED_COMMANDS"])


class Lines:
    """Stands in for stdout and keeps every line the bridge writes."""

    def __init__(self):
        self.written = queue.Queue()
        self.partial = ""

    def write(self, text):
        self.partial += text
        while "\n" in self.partial:
            line, _, self.partial = self.partial.partition("\n")
            self.written.put(line)

    def flush(self):
        pass

    def next(self):
        return json.loads(self.written.get(timeout=20))


def ask(ready, method, path, body=None):
    """The plugin's side: one request on the socket the rendezvous file names."""
    with open(ready["rendezvous"], encoding="utf-8") as file:
        where = json.load(file)
    payload = b"" if body is None else json.dumps(body).encode()
    head = f"{method} {path} HTTP/1.1\r\nAuthorization: Bearer {where['token']}\r\n"
    with socket.socket(socket.AF_UNIX) as plugin:
        plugin.settimeout(30)
        plugin.connect(where["socket"])
        plugin.sendall(f"{head}Content-Length: {len(payload)}\r\n\r\n".encode() + payload)
        answer = b""
        while True:
            piece = plugin.recv(65536)
            if not piece:
                break
            answer += piece
    return json.loads(answer.partition(b"\r\n\r\n")[2])


class SessionTest(FileCase):
    """A tab's bridge from its `init` line to the end of its stdin, as the app and the plugin see it."""

    def setUp(self):
        super().setUp()
        # A Unix socket's path holds about a hundred bytes: a long TMPDIR leaves a session's no room.
        handle = tempfile.TemporaryDirectory(dir=None if len(tempfile.gettempdir()) < 60 else "/tmp")
        self.addCleanup(handle.cleanup)
        doubles = {
            "BASE": os.path.join(handle.name, "cm"),
            "install_marketplace": lambda files, target, root: "current",
            "cli_version": lambda: "2.1.325",
            "release_left_worktrees": lambda *_: None,
            # A poll with nothing to take answers soon, so a missing command fails the test quickly.
            "POLL_S": 1,
        }
        patcher = mock.patch.dict(PROGRAM, doubles)
        patcher.start()
        self.addCleanup(patcher.stop)

    @contextlib.contextmanager
    def session(self):
        failures = []

        def run():
            try:
                PROGRAM["main"]()
            except BaseException as error:  # noqa: BLE001
                failures.append(error)

        reader, writer = os.pipe()
        out = Lines()
        files = {".claude-plugin/plugin.json": '{"name":"cm"}\n', "hooks/register.ts": "export {};\n"}
        with os.fdopen(reader, encoding="utf-8") as stdin, os.fdopen(writer, "w", encoding="utf-8") as app:
            with mock.patch.object(sys, "stdin", stdin), mock.patch.object(sys, "stdout", out):
                tab = threading.Thread(target=run, daemon=True)
                tab.start()
                app.write(json.dumps({"type": "init", "token": TOKEN, "session": "0" * 16, "files": files}) + "\n")
                app.flush()
                self.app = app
                try:
                    yield out.next(), out
                finally:
                    app.close()
                    tab.join(20)
        self.assertEqual((tab.is_alive(), failures, out.partial), (False, [], ""))

    def say(self, command):
        self.app.write(json.dumps(command) + "\n")
        self.app.flush()

    def test_the_plugin_gets_only_the_checked_fields_of_what_the_app_sent(self):
        folder = self.plain("a.txt")
        with standing_in(folder), self.session() as (ready, _):
            self.say({"type": "fill_prompt", "requestId": "p-1", "text": "x", "mode": "insert"})
            self.say({"type": "fill_prompt", "requestId": "p-2", "text": "@a.txt ", "mode": "replace", "x": 1})
            self.say({"type": "stop_task", "requestId": "S-3", "task": "bash_7"})
            self.say({"type": "stop_task", "requestId": "s-4", "task": "bash_7", "shell_id": "rm"})
            self.say({"type": "set_fast", "requestId": "m-5", "isOn": "on"})
            self.say({"type": "set_output_style", "requestId": "m-6", "name": "Concise", "path": "/etc"})
            self.say({"type": "read_modes", "requestId": "m-7"})
            self.say({"type": "abort", "turn": "t1"})
            expected = [
                {"type": "fill_prompt", "requestId": "p-2", "text": "@a.txt ", "mode": "replace"},
                {"type": "stop_task", "requestId": "s-4", "task": "bash_7"},
                {"type": "set_output_style", "requestId": "m-6", "name": "Concise"},
                {"type": "read_modes"},
                {"type": "abort", "turn": "t1"},
            ]
            taken = []
            for _ in range(5):
                if len(taken) >= len(expected):
                    break
                taken += ask(ready, "GET", "/commands")["commands"]
            self.assertEqual(taken, expected)

    def test_an_image_is_saved_as_often_as_its_message_goes_in(self):
        image = {"type": "image", "id": "p-1", "ext": "png"}
        with standing_in(self.plain("a.txt")), self.session() as (_, out):
            for data in (b"a picture", b"a picture", b"the picture"):
                self.say({**image, "data": base64.b64encode(data).decode()})
                saved = out.next()
                self.assertEqual((saved["type"], saved["id"]), ("image_saved", "p-1"), saved)
                with open(saved["path"], "rb") as file:
                    self.assertEqual(file.read(), data)
                self.assertEqual(os.listdir(os.path.dirname(saved["path"])), ["p-1.png"])

    def test_the_app_is_answered_with_the_session_folders_files(self):
        folder = self.plain("a.txt", "src/main.rs")
        with standing_in(folder), self.session() as (_, out):
            self.say({"type": "list_files", "requestId": "f-9", "query": "ma", "root": folder, "limit": 12})
            answer = out.next()
            self.say({"type": "list_files", "requestId": "f-10", "query": "", "root": "/etc"})
            refused = out.next()
        entries = [{"path": "src/main.rs", "isDir": False}]
        self.assertEqual(answer, {"type": "files", "requestId": "f-9", "entries": entries, "isPartial": False})
        self.assertEqual(refused, {"type": "files_failed", "requestId": "f-10"})


class NoShellTest(FileCase):
    def test_the_listing_names_no_shell_and_starts_no_process_of_its_own(self):
        with open(os.path.join(HERE, "files.py"), encoding="utf-8") as file:
            source = file.read()
        for word in ("subprocess", "shell", "os.system", "os.popen", "os.exec", "os.spawn", "/bin/sh"):
            self.assertNotIn(word, source)

    def test_every_process_a_listing_starts_is_git_from_a_list_of_arguments(self):
        root = self.repository()
        tree = self.worktree(root, "x")
        os.makedirs(os.path.join(root, "packages"))
        plain = self.plain("a.txt")
        with mock.patch.object(subprocess, "Popen", wraps=subprocess.Popen) as started:
            with standing_in(os.path.join(root, "packages")):
                self.listed(root=tree)
            with standing_in(plain):
                self.listed()
        self.assertTrue(started.call_args_list)
        for call in started.call_args_list:
            argv = call.args[0]
            self.assertIsInstance(argv, list)
            self.assertEqual(argv[:5], list(PROGRAM["GIT"]))
            self.assertFalse(call.kwargs.get("shell", False))
        listings = [call.args[0] for call in started.call_args_list if "ls-files" in call.args[0]]
        self.assertEqual([argv[-5:] for argv in listings], [list(PROGRAM["LS_FILES"])] * 2)


if __name__ == "__main__":
    unittest.main()
