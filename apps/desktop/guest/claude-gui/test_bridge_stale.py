"""Checks what a starting bridge removes of the ones before it: what bridges that are gone left
behind, never the socket of one still serving a tab, however long that tab has been open.
Run: python3 -I test_bridge_stale.py
"""

import os
import socket
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = ""
for part in ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py"):
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102

LIVE = "a" * 32
GONE = "b" * 32
DAY = 24 * 3600


def age(path, seconds):
    then = time.time() - seconds
    os.utime(path, (then, then), follow_symlinks=False)


class RemoveStale(unittest.TestCase):
    def setUp(self):
        # Short: a socket's path has to fit in 108 bytes.
        self.base = tempfile.mkdtemp(prefix="cm-", dir="/tmp")
        PROGRAM["BASE"] = self.base
        self.servers = []

    def tearDown(self):
        for server in self.servers:
            server.close()
        for root, dirs, files in os.walk(self.base, topdown=False):
            for name in files:
                os.unlink(os.path.join(root, name))
            for name in dirs:
                os.rmdir(os.path.join(root, name))
        os.rmdir(self.base)

    def bridge_files(self, session, is_live):
        """What a bridge leaves in the base: its socket, rendezvous and images, all three days old."""
        path = os.path.join(self.base, f"s-{session}.sock")
        server = socket.socket(socket.AF_UNIX)
        server.bind(path)
        if is_live:
            server.listen(1)
            self.servers.append(server)
        else:
            server.close()
        rendezvous = os.path.join(self.base, f"s-{session}.json")
        with open(rendezvous, "w", encoding="utf-8") as file:
            file.write("{}")
        images = os.path.join(self.base, f"s-{session}-images")
        os.mkdir(images)
        with open(os.path.join(images, "1.png"), "wb") as file:
            file.write(b"png")
        for each in (path, rendezvous, images):
            age(each, 3 * DAY)
        return {path, rendezvous, images}

    def present(self):
        return {os.path.join(self.base, name) for name in os.listdir(self.base)}

    def test_keeps_a_live_bridge_at_any_age_and_removes_a_gone_one(self):
        live = self.bridge_files(LIVE, is_live=True)
        gone = self.bridge_files(GONE, is_live=False)
        PROGRAM["remove_stale"]()
        self.assertEqual(self.present() & (live | gone), live)

    def test_keeps_what_is_recent_even_without_a_bridge(self):
        recent = os.path.join(self.base, f"s-{GONE}.json")
        with open(recent, "w", encoding="utf-8") as file:
            file.write("{}")
        PROGRAM["remove_stale"]()
        self.assertIn(recent, self.present())

    def test_leaves_what_is_not_a_bridge_s_and_never_follows_a_link(self):
        outside = tempfile.mkdtemp(prefix="cm-out-", dir="/tmp")
        try:
            kept = os.path.join(outside, "keep.txt")
            with open(kept, "w", encoding="utf-8") as file:
                file.write("x")
            link = os.path.join(self.base, f"s-{GONE}-images")
            os.symlink(outside, link)
            age(link, 3 * DAY)
            plugin = os.path.join(self.base, "plugin-0123")
            os.mkdir(plugin)
            age(plugin, 3 * DAY)
            PROGRAM["remove_stale"]()
            self.assertFalse(os.path.lexists(link))
            self.assertTrue(os.path.exists(kept))
            self.assertIn(plugin, self.present())
        finally:
            for name in os.listdir(outside):
                os.unlink(os.path.join(outside, name))
            os.rmdir(outside)


if __name__ == "__main__":
    unittest.main()
