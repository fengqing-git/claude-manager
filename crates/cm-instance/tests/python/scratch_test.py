"""Tests the helper that clears closed conversations' temporary files, in a made-up /tmp, home
folder and /proc.

Run: python3 -I scratch_test.py <folder holding clear.py>
"""

import errno
import json
import os
import sys
import tempfile
import time
import types
import unittest
from unittest import mock

sys.path.insert(0, sys.argv.pop(1))
import clear  # noqa: E402

HOUR = 3600
CLOSED = "11111111-2222-4333-8444-555555555555"
OTHER = "66666666-7777-4888-9999-aaaaaaaaaaaa"
# What `CLOSED` left in a folder.
FILES = {"scratchpad/try.py": b"print(1)\n", "scratchpad/copy/src/main.rs": b"fn main() {}\n" * 2000}


class Linux(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = os.path.realpath(temporary.name)
        self.tmp, self.home, self.proc = (os.path.join(self.root, name) for name in ("tmp", "home", "proc"))
        self.user = types.SimpleNamespace(pw_uid=os.getuid(), pw_dir=self.home)
        self.base = os.path.join(self.tmp, f"claude-{os.getuid()}", "s")
        os.makedirs(self.base)
        os.makedirs(os.path.join(self.home, ".claude", "sessions"))
        self.write(os.path.join(self.proc, "net/unix"), b"Num RefCount Path\n")
        self.program(1, cmdline=b"/sbin/init\0", links={"cwd": "/", "root": "/", "exe": "/sbin/init"})
        self.folder = self.leave(CLOSED)
        self.now = time.time() + 2 * HOUR

    def write(self, path, data):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as target:
            target.write(data)

    def leave(self, session):
        folder = os.path.join(self.base, clear.name_of(session))
        for name, data in FILES.items():
            self.write(os.path.join(folder, name), data)
        return folder

    def program(self, pid, links=(), fds=(), **files):
        """A process as /proc has it, its files' names with `_` for `/`."""
        folder = os.path.join(self.proc, str(pid))
        os.makedirs(os.path.join(folder, "fd"))
        os.makedirs(os.path.join(folder, "ns"))
        os.symlink("mnt:[4026531841]", os.path.join(folder, "ns", "mnt"))
        for number, target in enumerate(fds):
            os.symlink(target, os.path.join(folder, "fd", str(number)))
        for name, target in dict(links).items():
            os.symlink(target, os.path.join(folder, name))
        for name, data in files.items():
            self.write(os.path.join(folder, name), data)

    def register(self, session, pid):
        path = os.path.join(self.home, ".claude/sessions", f"{pid}.json")
        self.write(path, json.dumps({"pid": pid, "sessionId": session}).encode())

    def in_order(self, path, listdir=os.listdir):
        return sorted(listdir(path))

    def run_for(self, *sessions, **places):
        request = {"user": "someone", "quiet": HOUR, "sessions": list(sessions)}
        with mock.patch.object(clear.time, "time", return_value=self.now):
            return clear.run(request, self.user, tmp=self.tmp, proc=self.proc, **places)

    def assert_stays(self, why, *sessions):
        found = self.run_for(*(sessions or (CLOSED,)))
        self.assertEqual(found, {"cleared": {}, "kept": {CLOSED: why}})
        for name in FILES:
            self.assertTrue(os.path.exists(os.path.join(self.folder, name)), name)


class ClearTests(Linux):
    def test_a_folder_is_named_as_claude_code_names_it(self):
        self.assertEqual(clear.name_of(CLOSED), "348403568522")
        self.assertEqual(clear.name_of("00000000-0000-4000-8000-000000000006"), "038397873784", "always twelve digits")

    def test_a_closed_conversations_folder_goes_and_nothing_else(self):
        elsewhere = os.path.join(self.home, "project")
        self.write(os.path.join(elsewhere, "work.txt"), b"mine")
        os.symlink(elsewhere, os.path.join(self.folder, "scratchpad/project"))
        os.symlink("/nowhere", os.path.join(self.folder, "scratchpad/dangling"))
        other = self.leave(OTHER)
        found = self.run_for(CLOSED)
        self.assertEqual(found["kept"], {})
        self.assertEqual(list(found["cleared"]), [CLOSED])
        self.assertGreaterEqual(found["cleared"][CLOSED], len(FILES["scratchpad/copy/src/main.rs"]))
        self.assertEqual(os.listdir(self.base), [os.path.basename(other)])
        with open(os.path.join(elsewhere, "work.txt"), "rb") as kept:
            self.assertEqual(kept.read(), b"mine")

    def test_what_has_no_folder_or_is_no_conversation_is_passed_over(self):
        for sessions in ([OTHER], [], ["../../home", clear.name_of(CLOSED), CLOSED + "/.."]):
            self.assertEqual(self.run_for(*sessions), {"cleared": {}, "kept": {}})
        os.rename(os.path.dirname(self.base), os.path.join(self.tmp, "away"))
        self.assertEqual(self.run_for(CLOSED), {"cleared": {}, "kept": {}})

    def test_read_only_folders_go_too(self):
        for name in ("scratchpad/copy/src", "scratchpad/copy"):
            os.chmod(os.path.join(self.folder, name), 0o555)
        self.assertEqual(list(self.run_for(CLOSED)["cleared"]), [CLOSED])
        self.assertEqual(os.listdir(self.base), [])

    def test_a_link_on_the_way_to_the_folders_is_not_followed(self):
        away = os.path.join(self.home, "away")
        os.rename(os.path.dirname(self.base), away)
        os.symlink(away, os.path.dirname(self.base))
        self.assertEqual(self.run_for(CLOSED), {"cleared": {}, "kept": {}})
        self.assertEqual(os.listdir(os.path.join(away, "s")), [os.path.basename(self.folder)])

    def test_all_are_out_of_the_way_before_what_takes_time(self):
        self.leave(OTHER)
        seen = []

        def remove(path, **_):
            seen.append(sorted(os.listdir(self.base)))

        with mock.patch.object(clear.shutil, "rmtree", remove):
            self.run_for(CLOSED, OTHER)
        out = sorted(clear.name_of(session) + clear.GOING for session in (CLOSED, OTHER))
        self.assertEqual(seen, [out, out])

    def test_what_an_earlier_run_was_cut_short_in_goes(self):
        going = os.path.join(self.base, "123456789012" + clear.GOING)
        self.write(os.path.join(going, "half.txt"), b"left")
        self.write(os.path.join(self.base, "notes.cleared/file"), b"not ours")
        self.run_for(OTHER)
        names = sorted(os.listdir(self.base))
        self.assertEqual(names, sorted([os.path.basename(self.folder), "notes.cleared"]))


class LeftAloneTests(Linux):
    def an_hour_after_now(self):
        """What was made so far is quiet by the time of the run, what changes from here on is not."""
        time.sleep(0.05)
        self.now = time.time() + HOUR
        time.sleep(0.05)

    def test_a_folder_with_a_file_written_lately_stays(self):
        self.an_hour_after_now()
        with open(os.path.join(self.folder, "scratchpad/copy/src/main.rs"), "ab") as target:
            target.write(b"// more\n")
        self.assert_stays("recent")

    def test_a_folder_a_file_was_removed_from_lately_stays(self):
        gone = os.path.join(self.folder, "scratchpad/copy/gone.txt")
        self.write(gone, b"for a while")
        self.an_hour_after_now()
        os.unlink(gone)
        self.assert_stays("recent")

    def test_a_folder_read_lately_stays(self):
        read = os.path.join(self.folder, "scratchpad/try.py")
        os.utime(read, (self.now - HOUR + 60, 0))
        self.assert_stays("recent")
        # A file unpacked with a time to come says nothing of when it was read.
        os.utime(read, (self.now + HOUR, self.now + HOUR))
        self.assertEqual(list(self.run_for(CLOSED)["cleared"]), [CLOSED])

    @unittest.skipIf(os.getuid() == 0, "root reads everything")
    def test_a_folder_that_cannot_be_looked_into_stays(self):
        hidden = os.path.join(self.folder, "scratchpad/hidden")
        os.mkdir(hidden, 0)
        self.addCleanup(os.chmod, hidden, 0o700)
        self.assert_stays("unclear")

    def test_a_link_in_place_of_the_folder_stays_with_what_it_leads_to(self):
        elsewhere = os.path.join(self.home, "project")
        os.rename(self.folder, elsewhere)
        os.symlink(elsewhere, self.folder)
        self.assert_stays("unclear")


class InUseTests(Linux):
    def test_a_folder_a_program_uses_stays(self):
        inside = os.path.join(self.folder, "scratchpad")
        quiet = {"cmdline": b"sleep\0" + b"9\0", "maps": b"", "mountinfo": b"1 0 0:1 / / rw - ext4 /dev/vda1 rw\n"}
        uses = {
            "works in it": {"links": {"cwd": inside}},
            "runs from it": {"links": {"exe": f"{inside}/server"}},
            "is locked into it": {"links": {"root": self.folder}},
            "has a file open": {"fds": ["/dev/null", "socket:[4]", f"{inside}/log.txt"]},
            "has one open that is gone": {"fds": [f"{inside}/log.txt (deleted)"]},
            "loaded a library": {"maps": f"7f00-7f01 r-xp 00000000 00:2a 9 {inside}/lib.so\n".encode()},
            "names it": {"cmdline": f"python3\0{inside}/server.py\0".encode()},
            "was told of it": {"environ": f"HOME=/\0PATH=/bin:{inside}/venv/bin\0".encode()},
            "has it mounted": {"mountinfo": f"9 1 0:2a /claude-501/s/{os.path.basename(self.folder)}/x /work rw - tmpfs tmpfs rw\n".encode()},
        }
        for pid, (use, more) in enumerate(uses.items(), 100):
            with self.subTest(use):
                self.program(pid, **{**quiet, **more})
                self.assert_stays("used")
                os.rename(os.path.join(self.proc, str(pid)), os.path.join(self.proc, f"ended-{pid}"))
        self.assertEqual(list(self.run_for(CLOSED)["cleared"]), [CLOSED])

    def test_a_folder_with_a_socket_someone_listens_at_stays(self):
        line = f"0000: 00000002 00000000 00010000 0001 01 4 {self.folder}/scratchpad/app.sock\n"
        self.write(os.path.join(self.proc, "net/unix"), line.encode())
        self.assert_stays("used")

    def test_another_conversations_program_holds_only_its_own_folder(self):
        other = self.leave(OTHER)
        self.program(100, cmdline=b"node\0", links={"cwd": f"{other}/scratchpad"})
        found = self.run_for(CLOSED, OTHER)
        self.assertEqual(found["kept"], {OTHER: "used"})
        self.assertEqual(list(found["cleared"]), [CLOSED])

    def test_a_program_that_ends_meanwhile_uses_nothing(self):
        os.makedirs(os.path.join(self.proc, "100"))
        self.program(101, cmdline=b"", mountinfo=b"")
        contents = clear.contents

        def read(path):
            # Linux's answer for one that ended and was not waited for.
            if path.endswith("101/mountinfo"):
                raise OSError(errno.EINVAL, "Invalid argument")
            return contents(path)

        with mock.patch.object(clear, "contents", read):
            self.assertEqual(list(self.run_for(CLOSED)["cleared"]), [CLOSED])

    def test_one_that_ends_meanwhile_does_not_hide_the_mounts_of_others(self):
        name = os.path.basename(self.folder)
        mounted = f"9 1 0:2a /claude-501/s/{name}/x /work rw - tmpfs tmpfs rw\n".encode()
        self.program(100, cmdline=b"")
        self.program(101, cmdline=b"sh\0", mountinfo=mounted)
        with mock.patch.object(clear.os, "listdir", side_effect=self.in_order):
            self.assert_stays("used")

    def test_everything_stays_when_a_program_cannot_be_looked_at(self):
        with mock.patch.object(clear, "link", side_effect=PermissionError):
            with self.assertRaises(PermissionError):
                self.run_for(CLOSED)
        self.assertTrue(os.path.exists(self.folder))

    def test_programs_are_looked_at_as_root_and_files_as_the_user(self):
        steps = []

        def step(name, real):
            def taken(*arguments, **options):
                steps.append(name)
                return real(*arguments, **options)

            return taken

        with mock.patch.object(clear, "in_use", step("look", clear.in_use)), mock.patch.object(
            clear, "measure", step("measure", clear.measure)
        ), mock.patch.object(clear.os, "rename", step("move", os.rename)):
            self.run_for(CLOSED, as_root=step("root", lambda: None), as_user=step("user", lambda: None))
        self.assertEqual(steps, ["measure", "root", "look", "user", "move"])


class OpenTests(Linux):
    def test_a_conversation_claude_code_has_open_stays(self):
        self.program(100, cmdline=b"claude\0")
        self.register(CLOSED, 100)
        self.assert_stays("open")

    def test_a_registration_of_a_program_that_ended_holds_nothing(self):
        self.register(CLOSED, 100)
        self.write(os.path.join(self.home, ".claude/sessions/7.json"), b"{")
        self.write(os.path.join(self.home, ".claude/sessions/8.json"), b"[1]")
        os.symlink("/nowhere", os.path.join(self.home, ".claude/sessions/9.json"))
        self.assertEqual(list(self.run_for(CLOSED)["cleared"]), [CLOSED])

    def test_everything_stays_while_it_is_unclear_what_a_running_program_has_open(self):
        self.program(100, cmdline=b"claude\0")
        cut = json.dumps({"pid": 100, "sessionId": CLOSED})[:-9].encode()
        for registered in (b"", cut, b"[1]", b'{"pid":100}', b'{"sessionId":"%s"}' % CLOSED.encode()):
            with self.subTest(registered=registered):
                self.write(os.path.join(self.home, ".claude/sessions/100.json"), registered)
                with self.assertRaises((ValueError, KeyError, TypeError)):
                    self.run_for(CLOSED)
                self.assertTrue(os.path.exists(self.folder))

    def test_everything_stays_while_a_running_program_registers_anew(self):
        self.program(100, cmdline=b"claude\0")
        self.register(CLOSED, 100)
        with mock.patch.object(clear.os, "open", side_effect=FileNotFoundError):
            with self.assertRaises(FileNotFoundError):
                self.run_for(CLOSED)
        self.assertTrue(os.path.exists(self.folder))

    def test_a_conversation_claude_code_is_just_taking_up_stays(self):
        self.program(100, cmdline=f"claude\0--resume\0{CLOSED}\0".encode())
        self.assert_stays("used")

    def test_everything_stays_when_what_is_open_cannot_be_read(self):
        with mock.patch.object(clear.os, "open", side_effect=PermissionError):
            self.register(OTHER, 100)
            with self.assertRaises(PermissionError):
                self.run_for(CLOSED)
        self.assertTrue(os.path.exists(self.folder))


if __name__ == "__main__":
    unittest.main()
