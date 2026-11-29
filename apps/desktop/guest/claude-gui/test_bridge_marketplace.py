"""Checks how bridge.py keeps the plugin's marketplace folder. Run: python3 -I test_bridge_marketplace.py

Everything happens in a scratch folder. Root's script is the bridge's own, run as this user with
only `chown` replaced by a note of what it was asked (and util-linux's `flock` by the same call
where it is missing, as on macOS); sudo is never started. How the bridge asks sudo is in
test_bridge_sudo.py.
"""

import fcntl
import json
import os
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = ""
for part in ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py"):
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102


def refuse_root(arguments):
    raise AssertionError("a test reached the real sudo")


# Anything a test forgets to point at its scratch folder fails instead of touching this machine.
PROGRAM.update(
    BASE=os.path.join(os.devnull, "cm"),
    MARKETPLACE=os.path.join(os.devnull, "marketplace"),
    NOTES_HOME=os.devnull,
)
PROGRAM["run_as_root"] = refuse_root

install_marketplace = PROGRAM["install_marketplace"]
marketplace_tree = PROGRAM["marketplace_tree"]
tree_entries = PROGRAM["tree_entries"]
entries_digest = PROGRAM["entries_digest"]
read_entries = PROGRAM["read_entries"]
SCRIPT = PROGRAM["MARKETPLACE_SCRIPT"]
MANIFEST = PROGRAM["MARKETPLACE_MANIFEST"].encode()
ME = os.getuid()

FILES = {
    ".claude-plugin/plugin.json": '{"name":"cm","version":"0.1.3"}\n',
    "hooks/hooks.json": '{"module":"./register.ts"}\n',
    "hooks/register.ts": "export default () => {};\n",
}
NEWER = {**FILES, "hooks/register.ts": "export default () => 2;\n", "hooks/channel.ts": "export {};\n"}


# flock(1) for the script's PATH where there is none: flock(2) on the descriptor it names.
FLOCK = """
import fcntl, sys, time
arguments = sys.argv[1:]
wait = float(arguments[arguments.index("-w") + 1]) if "-w" in arguments else None
deadline = None if wait is None else time.monotonic() + wait
while True:
    try:
        fcntl.flock(int(arguments[-1]), fcntl.LOCK_EX | fcntl.LOCK_NB)
        break
    except BlockingIOError:
        if deadline is not None and time.monotonic() > deadline:
            sys.exit(1)
        time.sleep(0.02)
"""
if shutil.which("flock", path="/usr/sbin:/usr/bin:/sbin:/bin"):
    STAND_INS = ""
else:
    STAND_INS = f"flock() {{ {shlex.quote(sys.executable)} -I -c {shlex.quote(FLOCK)} \"$@\"; }}\n"


def wanted(files):
    """What the folder should hold, by path: (mode, bytes) for a file, (mode, None) for a folder."""
    listing = {".claude-plugin/marketplace.json": (0o644, MANIFEST)}
    listing.update({f"cm/{name}": (0o644, text.encode()) for name, text in files.items()})
    for path in list(listing):
        while "/" in path:
            path = path.rpartition("/")[0]
            listing[path] = (0o755, None)
    return listing


def on_disk(root):
    """What a folder holds, as `wanted` tells it; anything but a file or a folder shows as such."""
    seen = {}
    for folder, folders, files in os.walk(root):
        for name in folders + files:
            path = os.path.join(folder, name)
            info = os.lstat(path)
            content = None
            if stat.S_ISREG(info.st_mode):
                with open(path, "rb") as file:
                    content = file.read()
            elif not stat.S_ISDIR(info.st_mode):
                content = "neither a file nor a folder"
            seen[os.path.relpath(path, root)] = (stat.S_IMODE(info.st_mode), content)
    return seen


class Root:
    """Stands in for root: runs the script it is given as this user. `chown` is the one thing a
    person cannot do, so it only notes what it was asked, or does what a test puts in its place."""

    def __init__(self, folder, shell="/bin/sh", chown=None, cwd=None):
        self.cwd = cwd or folder
        self.notes = os.path.join(folder, "chown.txt")
        self.shell = shell
        self.chown = chown or 'printf "%s\\n" "$*" >> "$CHOWN_NOTES"'
        self.runs = 0
        self.code = None

    def __call__(self, arguments):
        self.runs += 1
        script = f"chown() {{ {self.chown}; }}\n{STAND_INS}{SCRIPT}"
        command = [self.shell, "-c", script, "cm-marketplace", *arguments]
        environment = {"CHOWN_NOTES": self.notes}
        done = subprocess.run(command, cwd=self.cwd, env=environment, capture_output=True, timeout=60)
        self.code = done.returncode
        return done.returncode == 0

    def chowned(self):
        with open(self.notes, encoding="utf-8") as file:
            return file.read().splitlines()


class MarketplaceTest(unittest.TestCase):
    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        # Names a shell would trip over if a path ever became part of the script.
        self.folder = os.path.join(os.path.realpath(handle.name), "it's $(id) \"x\" ;y *")
        self.base = os.path.join(self.folder, "cache")
        os.makedirs(self.base, mode=0o700)
        self.parent = os.path.join(self.folder, "share", "cm")
        self.target = os.path.join(self.parent, "marketplace")
        self.stamp = self.target + ".digest"
        patcher = mock.patch.dict(PROGRAM, {"BASE": self.base})
        patcher.start()
        self.addCleanup(patcher.stop)
        self.root = Root(self.folder)

    def install(self, files=FILES, root=None, owner=ME):
        return install_marketplace(files, self.target, root or self.root, owner)

    def digest(self, files=FILES):
        return entries_digest(tree_entries(marketplace_tree(files)))

    def stamped(self):
        with open(self.stamp, encoding="ascii") as file:
            return file.read()

    def assert_exactly(self, files):
        self.assertEqual(on_disk(self.target), wanted(files))
        self.assertEqual(stat.S_IMODE(os.lstat(self.target).st_mode), 0o755)
        self.assertEqual(self.stamped(), self.digest(files) + "\n")
        self.assertEqual(sorted(os.listdir(self.parent)), [".lock", "marketplace", "marketplace.digest"])
        self.assertEqual(os.listdir(self.base), ["marketplace.lock"])

    def test_the_digest_does_not_depend_on_the_order_files_come_in(self):
        backwards = dict(reversed(list(FILES.items())))
        self.assertEqual(list(backwards), list(FILES)[::-1])
        self.assertEqual(self.digest(backwards), self.digest(FILES))
        self.assertEqual(self.digest(FILES), self.digest(json.loads(json.dumps(FILES))))
        self.assertNotEqual(self.digest(NEWER), self.digest(FILES))

    def test_the_digest_is_made_the_way_earlier_stamps_were(self):
        # Worked out with shasum: sha256 of [["a/",null],["a/b","<sha256 of x>"]].
        entries = {"a/b": "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881", "a/": None}
        self.assertEqual(entries_digest(entries), "a3c23a2dfac2e8258932790639a5f80aafe38a56d4f39e36dafe1cf093416f31")
        self.assertEqual(tree_entries({"a/b": b"x"}), entries)

    def test_a_missing_folder_is_installed_whole(self):
        self.assertEqual(self.install(), "installed")
        self.assert_exactly(FILES)
        manifest = json.loads(MANIFEST)
        self.assertEqual((manifest["name"], manifest["owner"]), ("claude-manager", {"name": "Claude Manager"}))
        self.assertTrue(manifest["description"])
        plugin = {"name": "cm", "source": "./cm", "description": "Mirrors the session to the desktop chat view."}
        self.assertEqual(manifest["plugins"], [plugin])

    def test_root_is_asked_to_own_the_folder_before_it_is_moved_in(self):
        self.install()
        parent, copy = self.root.chowned()
        self.assertEqual(parent, f"root:root {self.parent}")
        self.assertRegex(copy, "^-R root:root " + re.escape(self.parent) + r"/\.marketplace\.\w{6}/new$")

    def test_a_second_start_writes_nothing(self):
        self.install()
        before = os.lstat(self.target).st_ino
        self.assertEqual(self.install(), "current")
        self.assertEqual((self.root.runs, os.lstat(self.target).st_ino), (1, before))

    def test_a_changed_file_is_put_back_and_told_apart_from_an_install(self):
        self.install()
        with open(os.path.join(self.target, "cm", "hooks", "register.ts"), "a", encoding="utf-8") as file:
            file.write("// changed\n")
        self.assertEqual(self.install(), "repaired")
        self.assert_exactly(FILES)
        self.assertEqual(self.install(), "current")

    def test_a_newer_plugin_over_an_untouched_folder_is_an_install(self):
        self.install()
        self.assertEqual(self.install(NEWER), "installed")
        self.assert_exactly(NEWER)
        self.assertEqual(self.install(FILES), "installed")
        self.assert_exactly(FILES)

    def test_anything_that_is_not_ours_in_the_folder_is_a_change(self):
        hooks = os.path.join(self.target, "cm", "hooks")
        elsewhere = os.path.join(self.folder, "elsewhere.json")
        with open(elsewhere, "w", encoding="utf-8") as file:
            file.write(FILES["hooks/hooks.json"])

        def add_file():
            with open(os.path.join(hooks, "extra.ts"), "w", encoding="utf-8") as file:
                file.write("export {};\n")

        def swap_for_a_link():
            os.unlink(os.path.join(hooks, "hooks.json"))
            os.symlink(elsewhere, os.path.join(hooks, "hooks.json"))

        changes = {
            "an extra file": add_file,
            "an empty folder": lambda: os.mkdir(os.path.join(self.target, "cm", "empty"), 0o755),
            "a file gone": lambda: os.unlink(os.path.join(hooks, "register.ts")),
            "a link to the same words": swap_for_a_link,
            "a pipe": lambda: os.mkfifo(os.path.join(hooks, "pipe")),
            "a file others may write": lambda: os.chmod(os.path.join(hooks, "hooks.json"), 0o666),
            "a folder others may write": lambda: os.chmod(hooks, 0o777),
            "a folder with a special bit": lambda: os.chmod(self.target, 0o1755),
        }
        self.install()
        for name, change in changes.items():
            with self.subTest(name):
                change()
                self.assertEqual(self.install(), "repaired")
                self.assert_exactly(FILES)
        with open(elsewhere, encoding="utf-8") as file:
            self.assertEqual(file.read(), FILES["hooks/hooks.json"])

    def test_the_folder_above_is_made_plain_too(self):
        os.makedirs(self.parent)
        # Debian's /usr/local hands its group down this way; not every system lets a person set it.
        os.chmod(self.parent, 0o2777)
        self.assertEqual(self.install(), "installed")
        self.assertEqual(stat.S_IMODE(os.lstat(self.parent).st_mode), 0o755)
        self.assert_exactly(FILES)

    def test_a_link_where_the_folder_should_be_is_replaced_and_never_followed(self):
        self.install()
        real = os.path.join(self.folder, "real")
        os.rename(self.target, real)
        os.symlink(real, self.target)
        self.assertEqual(self.install(), "repaired")
        self.assertFalse(os.path.islink(self.target))
        self.assert_exactly(FILES)
        self.assertEqual(on_disk(real), wanted(FILES))

    def test_a_folder_nobody_stamped_is_only_installed_over(self):
        os.makedirs(os.path.join(self.target, "cm"))
        with open(os.path.join(self.target, "cm", "old.ts"), "w", encoding="utf-8") as file:
            file.write("by hand\n")
        self.assertEqual(self.install(), "installed")
        self.assert_exactly(FILES)

    def test_a_folder_or_a_stamp_that_went_missing_or_wrong(self):
        self.install()
        os.rename(self.target, os.path.join(self.folder, "taken"))
        self.assertEqual(self.install(), "repaired")
        self.assert_exactly(FILES)
        os.unlink(self.stamp)
        self.assertEqual(self.install(), "current")
        self.assertFalse(os.path.exists(self.stamp))
        self.assertEqual(self.install(NEWER), "installed")
        os.unlink(self.stamp)
        os.makedirs(os.path.join(self.stamp, "inside"))
        self.assertEqual(self.install(FILES), "repaired")
        self.assert_exactly(FILES)
        # A link to the right words is still not the stamp an install left, and root writes no link.
        kept = os.path.join(self.folder, "kept.digest")
        os.rename(self.stamp, kept)
        os.symlink(kept, self.stamp)
        self.assertEqual(self.install(NEWER), "repaired")
        self.assert_exactly(NEWER)
        with open(kept, encoding="ascii") as file:
            self.assertEqual(file.read(), self.digest(FILES) + "\n")

    def test_a_root_that_fails_leaves_the_session_and_the_old_folder_alone(self):
        self.install()

        def raising(arguments):
            raise OSError("no sudo here")

        for failing in (lambda arguments: False, raising):
            self.assertEqual(self.install(NEWER, root=failing), "unavailable")
            self.assert_exactly(FILES)

    def test_a_write_that_did_not_take_is_not_called_an_install(self):
        self.assertEqual(self.install(root=lambda arguments: True), "unavailable")
        self.assertFalse(os.path.exists(self.parent))
        self.assertEqual(os.listdir(self.base), ["marketplace.lock"])
        # Somebody else's files are not ours, whatever they hold.
        self.assertEqual(self.install(owner=ME + 1), "unavailable")
        self.assertEqual((self.root.runs, on_disk(self.target)), (1, wanted(FILES)))

    def test_names_that_leave_the_plugin_are_refused_as_the_plugin_folder_refuses_them(self):
        for name in ("../x", "/etc/x", "hooks/../../x", "..", "a/.."):
            with self.subTest(name):
                files = {**FILES, name: "x"}
                with self.assertRaisesRegex(ValueError, "bad plugin path"):
                    marketplace_tree(files)
                with self.assertRaisesRegex(ValueError, "bad plugin path"):
                    PROGRAM["install_plugin"](files)
                self.assertEqual(self.install(files), "unavailable")
        self.assertEqual(self.root.runs, 0)
        self.assertFalse(os.path.exists(self.parent))
        self.assertEqual([name for name in os.listdir(self.base) if name != "marketplace.lock"], [])

    def test_names_land_where_the_plugin_folder_puts_them(self):
        tree = marketplace_tree({"hooks//a.ts": "a", "./b.ts": "b", "c/./d.ts": "d"})
        self.assertEqual(sorted(tree)[1:], ["cm/b.ts", "cm/c/d.ts", "cm/hooks/a.ts"])
        for files in ({"a.ts": "1", "./a.ts": "2"}, {"": "x"}, {"./": "x"}, {"a.ts": 7}, {"a.ts": None}):
            with self.subTest(files), self.assertRaises(ValueError):
                marketplace_tree(files)

    def test_a_folder_too_big_to_be_ours_is_not_read_through(self):
        self.install()
        self.assertEqual(read_entries(self.target, ME), tree_entries(marketplace_tree(FILES)))
        with mock.patch.dict(PROGRAM, {"MAX_MARKETPLACE_BYTES": len(MANIFEST)}):
            self.assertIsNone(read_entries(self.target, ME))
        with mock.patch.dict(PROGRAM, {"MAX_MARKETPLACE_ENTRIES": 7}):
            self.assertIsNone(read_entries(self.target, ME))
        with mock.patch.dict(PROGRAM, {"MAX_MARKETPLACE_ENTRIES": 8}):
            self.assertIsNotNone(read_entries(self.target, ME))
        deep = os.path.join(self.target, *["d"] * 40)
        os.makedirs(deep, mode=0o755)
        with mock.patch.dict(PROGRAM, {"MAX_MARKETPLACE_ENTRIES": 30}):
            self.assertIsNone(read_entries(self.target, ME))

    def test_only_one_bridge_writes_at_a_time(self):
        held, has_waited = PROGRAM["lock_marketplace"]()
        self.assertFalse(has_waited)
        with mock.patch.dict(PROGRAM, {"MARKETPLACE_TIMEOUT_S": 0.2}):
            self.assertEqual(self.install(), "unavailable")
        self.assertEqual(self.root.runs, 0)
        os.close(held)
        self.assertEqual(self.install(), "installed")

    def behind_another_bridge(self, ahead):
        """What a bridge answers, and how often it ran root, when it had to wait for `ahead`."""
        held, _ = PROGRAM["lock_marketplace"]()
        is_waiting, flock = threading.Event(), fcntl.flock

        def noted(descriptor, how):
            try:
                flock(descriptor, how)
            except BlockingIOError:
                is_waiting.set()
                raise

        late, answers = Root(self.folder), []
        behind = threading.Thread(target=lambda: answers.append(self.install(root=late)), daemon=True)
        with mock.patch.object(fcntl, "flock", noted):
            behind.start()
            self.assertTrue(is_waiting.wait(30))
            ahead()
            os.close(held)
            behind.join(30)
        return answers, late.runs

    def test_a_bridge_that_waited_finds_the_folder_done(self):
        def ahead():
            tree = marketplace_tree(FILES)
            PROGRAM["replace_marketplace"](tree, tree_entries(tree), self.target, self.root, ME)

        self.assertEqual(self.behind_another_bridge(ahead), (["current"], 0))
        self.assert_exactly(FILES)

    def test_a_bridge_that_waited_for_one_that_failed_does_not_try_again(self):
        self.assertEqual(self.behind_another_bridge(lambda: None), (["unavailable"], 0))
        self.assertFalse(os.path.exists(self.parent))

    def test_the_script_takes_no_link_and_leaves_nothing_behind(self):
        self.install()
        os.makedirs(os.path.join(self.parent, ".marketplace.killed", "old"))
        stage = os.path.join(self.folder, "stage")
        os.makedirs(os.path.join(stage, "cm"))
        os.symlink("/etc/passwd", os.path.join(stage, "cm", "passwd"))
        self.assertFalse(self.root([stage, self.target, "0" * 64]))
        self.assert_exactly(FILES)

    def test_the_script_waits_for_the_other_writer_and_leaves_its_staging_alone(self):
        self.install()
        # The monitoring helper writing the folder: its lock held, its staging folder there.
        theirs = os.path.join(self.parent, ".marketplace.helper")
        os.makedirs(os.path.join(theirs, "new"))
        stage = os.path.join(self.folder, "stage")
        PROGRAM["write_tree"](stage, marketplace_tree(NEWER))
        held = os.open(os.path.join(self.parent, ".lock"), os.O_RDWR)
        self.addCleanup(os.close, held)
        fcntl.flock(held, fcntl.LOCK_EX)
        answers = []
        script = threading.Thread(target=lambda: answers.append(self.root([stage, self.target, self.digest(NEWER)])))
        script.start()
        time.sleep(1)
        self.assertTrue(script.is_alive())
        self.assertTrue(os.path.isdir(os.path.join(theirs, "new")))
        self.assertEqual(on_disk(self.target), wanted(FILES))
        fcntl.flock(held, fcntl.LOCK_UN)
        script.join(30)
        self.assertEqual(answers, [True])
        # Once it has the lock, what is left there is nobody's.
        self.assertFalse(os.path.exists(theirs))
        self.assert_exactly(NEWER)

    def test_the_lock_is_never_a_link(self):
        elsewhere = os.path.join(self.folder, "elsewhere")
        with open(elsewhere, "w", encoding="utf-8") as file:
            file.write("not the lock's\n")
        os.makedirs(self.parent)
        os.symlink(elsewhere, os.path.join(self.parent, ".lock"))
        self.assertEqual(self.install(), "installed")
        self.assertTrue(stat.S_ISREG(os.lstat(os.path.join(self.parent, ".lock")).st_mode))
        with open(elsewhere, encoding="utf-8") as file:
            self.assertEqual(file.read(), "not the lock's\n")
        self.assert_exactly(FILES)

    def test_the_script_keeps_the_old_folder_when_the_bridge_has_given_up(self):
        self.install()
        stage = os.path.join(self.folder, "stage")
        PROGRAM["write_tree"](stage, marketplace_tree(NEWER))
        # A bridge that stops waiting removes its stage: here, right after root copied it.
        late = Root(self.folder, chown='[ "$1" != -R ] || rm -rf "$stage"')
        self.assertFalse(late([stage, self.target, self.digest(NEWER)]))
        self.assertFalse(os.path.exists(stage))
        self.assert_exactly(FILES)

    def test_the_script_wants_whole_paths_and_all_three_words(self):
        self.install()
        stage, digest = os.path.join(self.folder, "stage"), self.digest(NEWER)
        PROGRAM["write_tree"](stage, marketplace_tree(NEWER))
        for arguments in (["stage", self.target, digest], [stage, "marketplace", digest]):
            self.assertEqual((self.root(arguments), self.root.code), (False, 2))
        self.assertFalse(self.root([stage, self.target]))
        self.assert_exactly(FILES)
        self.assertTrue(self.root([stage, self.target, digest]))
        self.assert_exactly(NEWER)

    def test_the_script_does_not_mind_where_it_is_started(self):
        closed, shut = os.path.join(self.folder, "closed"), os.path.join(self.folder, "shut-then-sh")
        os.mkdir(closed)
        self.addCleanup(os.chmod, closed, 0o700)
        # The tab's folder, once nobody may stand in it: as a shared folder can be to root.
        with open(shut, "w", encoding="utf-8") as file:
            file.write('#!/bin/sh\nchmod 000 .\nexec /bin/sh "$@"\n')
        os.chmod(shut, 0o755)
        self.assertEqual(self.install(root=Root(self.folder, shell=shut, cwd=closed)), "installed")
        self.assertEqual(stat.S_IMODE(os.lstat(closed).st_mode), 0)
        self.assert_exactly(FILES)

    @unittest.skipUnless(os.path.exists("/bin/dash"), "needs dash, the sh of the account's Linux")
    def test_the_script_is_plain_sh(self):
        dash = Root(self.folder, shell="/bin/dash")
        self.assertEqual(self.install(root=dash), "installed")
        self.assert_exactly(FILES)
        os.chmod(os.path.join(self.target, "cm"), 0o700)
        self.assertEqual(self.install(NEWER, root=dash), "repaired")
        self.assert_exactly(NEWER)


if __name__ == "__main__":
    unittest.main()
