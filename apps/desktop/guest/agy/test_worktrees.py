"""Checks what the relay does with git worktrees: its program on its input, a made-up agy, real
repositories made for one test. Run: python3 -I test_worktrees.py

How a worktree is made, opened and refused is Codex's program (../codex/test_worktrees.py), and the
list, the removal and the locks are the bridge's (../claude-gui/test_worktrees.py). Here is what is
agy's own: the keeper holds it, and the program stands in it.
"""

import json
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102
SCRATCH = {"__file__": os.path.join(HERE, "../claude-gui/scratch_repos.py"), "__name__": "scratch_repos"}
with open(SCRATCH["__file__"], encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"), SCRATCH)  # noqa: S102
ScratchCase = SCRATCH["ScratchCase"]


class TreeTest(RelayTest, ScratchCase):
    def setUp(self):
        ScratchCase.setUp(self)
        RelayTest.setUp(self)
        self.root = self.repository()
        self.trusts(self.root)
        self.path = os.path.join(self.root, ".claude/worktrees/fix-login")

    def opened(self, **init):
        relay = self.joined(cwd=self.root, **init)
        relay.do("echo", word="up")
        return relay

    def is_keepers(self):
        return self.lock_of(self.path) or "", f"agy session fix-login (pid {self.keeper_of()} start "

    def answer(self, relay, request, **command):
        relay.write({"requestId": request, **command})
        return relay.until(lambda: [one for one in relay.told if one.get("requestId") == request])[0]

    def test_a_new_conversation_begins_in_the_worktree_that_is_made(self):
        relay = self.opened(worktree={"name": "fix-login", "base": "fresh"})
        relay.wait_type("started")
        kinds = [one["type"] for one in relay.told if one["type"] != "took"]
        self.assertEqual(kinds, ["joined", "worktree_opening", "worktree_opened", "started"])
        told = relay.wait_type("worktree_opened")
        self.assertEqual((told["path"], told["change"], told["branch"]), (self.path, "created", "worktree-fix-login"))
        self.assertEqual(relay.do("env", names=[])["cwd"], self.path)
        lock, own = self.is_keepers()
        self.assertTrue(lock.startswith(own), lock)
        # What the app asks is meant from the tab's folder all the same.
        self.assertEqual(self.answer(relay, "r-1", type="repo_info")["branch"], "main")

    def test_it_has_the_whole_project_in_it_whichever_folder_the_tab_is_in(self):
        below = os.path.join(self.root, "below")
        os.makedirs(below)
        self.trusts(below)
        failed = {"type": "failed", "reason": "not_trusted", "message": self.root, "said": None}
        for wanted in ({"worktree": {"name": "fix-login"}}, {"worksIn": self.path}):
            self.assertEqual(self.run_relay(cwd=below, **wanted).wait_type("failed"), failed)
        self.assertFalse(os.path.exists(self.path))
        relay = self.joined(cwd=below, worktree={"name": "fix-login"}, trustsFolder=True)
        self.assertEqual(relay.do("env", names=[])["cwd"], self.path)
        with open(self.settings, encoding="utf-8") as file:
            self.assertEqual(json.load(file)["trustedWorkspaces"], [below, self.root])
        relay.write({"type": "end"})
        relay.end()
        again = self.joined(cwd=below, worksIn=self.path)
        self.assertEqual(again.do("env", names=[])["cwd"], self.path)

    def test_it_is_held_over_a_break_and_let_go_at_the_end(self):
        relay = self.opened(worktree={"name": "fix-login"})
        relay.drop()
        lock, own = self.is_keepers()
        self.assertTrue(lock.startswith(own), lock)
        after = self.rejoin(relay)
        self.assertEqual(after.wait_type("worktree_opened"), relay.wait_type("worktree_opened"))
        after.write({"type": "end"})
        self.assertEqual(after.end(), (0, b""))
        self.assertIsNone(self.lock_of(self.path))

    def test_it_is_let_go_before_somebody_has_read_all(self):
        source = changed(self.source, LAST_WORDS_WAIT_S=60)
        relay = self.run_relay(source, is_read=False, cwd=self.root, worktree={"name": "fix-login"})
        relay.ask("many", count=1, size=8 * 1024 * 1024)
        self.assertTrue(self.soon(lambda: os.path.isdir(self.path) and self.lock_of(self.path)))
        time.sleep(0.5)
        relay.write({"type": "end"})
        self.assertTrue(self.soon(lambda: self.lock_of(self.path) is None))
        self.assertIsNotNone(self.keeper_of())

    def test_what_a_removal_set_aside_goes_though_the_conversation_ends(self):
        other = self.worktree(self.root, "old", "worktree-old")
        tools = os.path.join(self.folder, "tools")
        os.mkdir(tools)
        with open(os.path.join(tools, "rm"), "w", encoding="utf-8") as file:
            file.write(f'#!/bin/sh\nsleep 1.5\nexec {shutil.which("rm")} "$@"\n')
        os.chmod(os.path.join(tools, "rm"), 0o755)
        self.environment["PATH"] = tools + ":" + os.environ["PATH"]
        relay = self.opened()
        gone = self.answer(relay, "w-1", type="worktree_remove", path=other, force=True)
        self.assertTrue(gone["ok"], gone)
        folder = os.path.dirname(other)
        self.assertEqual([one[:12] for one in os.listdir(folder)], [".cm-removing"])
        relay.write({"type": "end"})
        self.assertEqual(relay.end(), (0, b""))
        self.assertTrue(self.soon(lambda: os.listdir(folder) == []))

    def test_one_that_is_taken_up_holds_its_worktree(self):
        self.worktree(self.root, "fix-login")
        relay = self.opened(worksIn=self.path)
        self.assertEqual(relay.do("env", names=[])["cwd"], self.path)
        self.assertTrue(self.soon(lambda: self.lock_of(self.path)))
        lock, own = self.is_keepers()
        self.assertTrue(lock.startswith(own), lock)

    def test_why_there_is_none(self):
        relay = self.run_relay(cwd=self.root, worktree={"name": "fix-login", "isExisting": True})
        failed = {"type": "failed", "reason": "worktree", "message": "gone", "said": None}
        self.assertEqual(relay.wait_type("failed"), failed)
        relay.write({"type": "end"})
        self.assertEqual(relay.end(), (0, b""))

    def test_nobody_else_removes_it_and_the_tab_does_as_it_closes(self):
        relay = self.opened(worktree={"name": "fix-login"})
        relay.do("commands", seconds=self.seconds)
        chat, self.chat = self.chat, self.chat.replace("0", "d", 1)
        other = self.opened()
        gone = self.answer(other, "w-1", type="worktree_remove", path=self.path, force=True)
        self.assertEqual((gone["ok"], gone["reason"]), (False, "locked"))
        self.chat = chat
        gone = self.answer(relay, "w-2", type="worktree_remove", path=self.path, wait=True)
        self.assertEqual((gone["ok"], gone["isBranchDeleted"]), (True, True))
        self.assertFalse(os.path.exists(self.path))
        self.assertEqual(sleeping(self.seconds), [])


if __name__ == "__main__":
    unittest.main()
