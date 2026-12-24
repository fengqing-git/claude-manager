"""Checks what bridge.py passes on from the plugin's hello, how it remembers the plugin's seat, and
what it does itself for the worktree commands: which `claude` the plugin runs in, and the hand-over.
Run: python3 -I test_bridge_seat.py

A session here is the bridge's own main() on a thread in a scratch folder. The test is the app on
its stdin and stdout and the plugin on its socket; the marketplace install is stood in for, and so
is the answering of a worktree command, which test_worktrees.py checks on repositories of its own.
"""

import contextlib
import json
import os
import queue
import re
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import threading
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
INSTALL = PROGRAM["install_marketplace"]

TOKEN = "5" * 64
FILES = {".claude-plugin/plugin.json": '{"name":"cm"}\n', "hooks/register.ts": "export {};\n"}
HELLO = {"protocol": 2, "cli": "2.1.325", "model": "claude-opus-5-5", "effort": "xhigh", "session": None}
SEATS = {"plugin": "0.1.3", "tier": "prepend", "managed": True}
UNSAID = {"plugin": None, "tier": None, "managed": None, "baseRef": None}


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

    def rest(self):
        lines = []
        while not self.written.empty():
            lines.append(self.next())
        return lines


def post(ready, path, body, token=None, method="POST"):
    """The plugin's side: one request on the socket the rendezvous file names."""
    with open(ready["rendezvous"], encoding="utf-8") as file:
        where = json.load(file)
    payload = b"" if body is None else json.dumps(body).encode()
    head = f"{method} {path} HTTP/1.1\r\nAuthorization: Bearer {token or where['token']}\r\n"
    with socket.socket(socket.AF_UNIX) as plugin:
        plugin.settimeout(20)
        plugin.connect(where["socket"])
        plugin.sendall(f"{head}Content-Length: {len(payload)}\r\n\r\n".encode() + payload)
        answer = b""
        while True:
            piece = plugin.recv(65536)
            if not piece:
                break
            answer += piece
    return json.loads(answer.partition(b"\r\n\r\n")[2])


class BridgeCase(unittest.TestCase):
    """A bridge in a scratch folder: its hello alone, or a whole session."""

    def setUp(self):
        # A Unix socket's path holds about a hundred bytes: a long TMPDIR leaves a session's no room.
        handle = tempfile.TemporaryDirectory(dir=None if len(tempfile.gettempdir()) < 60 else "/tmp")
        self.addCleanup(handle.cleanup)
        self.base = os.path.join(handle.name, "cm")
        self.marker = os.path.join(self.base, "seated")
        self.installs = []
        # What each session that ended had its worktrees released with.
        self.released = []
        # Each `claude` a session heard from, (pid, start), as it was given to be noted.
        self.noted = []
        doubles = {
            "BASE": self.base,
            "install_marketplace": self.install,
            "cli_version": lambda: "2.1.325",
            "release_left_worktrees": lambda *arguments: self.released.append(arguments),
            "start_claude_note": self.noted.append,
        }
        patcher = mock.patch.dict(PROGRAM, doubles)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.sessions = 0

    def install(self, files, target, root):
        self.installs.append((files, target, root))
        return "repaired"

    def seat(self, is_taken=True):
        os.makedirs(self.base, mode=0o700, exist_ok=True)
        PROGRAM["set_seated"](is_taken)

    def is_seated(self):
        return os.path.lexists(self.marker)

    def hello(self, **said):
        """What the app is told when the plugin says hello with these words."""
        sent = []
        bridge = PROGRAM["Bridge"](TOKEN)
        bridge.emit = sent.append
        self.assertEqual(bridge.route("POST", "/hello", {**HELLO, "surface": "terminal", **said}), {"ok": True})
        (message,) = sent
        self.assertIs(bridge.greeted, True)
        return message

    @contextlib.contextmanager
    def session(self, **more):
        """A tab from its `init` line, with `more` in it, to the end of its stdin; gives the `ready`
        line and the rest."""
        self.sessions += 1
        failures = []

        def run():
            try:
                PROGRAM["main"]()
            except BaseException as error:  # noqa: BLE001
                failures.append(error)

        reader, writer = os.pipe()
        out = Lines()
        with os.fdopen(reader, encoding="utf-8") as stdin, os.fdopen(writer, "w", encoding="utf-8") as app:
            with mock.patch.object(sys, "stdin", stdin), mock.patch.object(sys, "stdout", out):
                tab = threading.Thread(target=run, daemon=True)
                tab.start()
                init = {"type": "init", "token": TOKEN, "session": f"{self.sessions:016x}", "files": FILES, **more}
                app.write(json.dumps(init) + "\n")
                app.flush()
                self.app = app
                try:
                    try:
                        ready = out.next()
                    except queue.Empty:
                        self.fail(f"no ready line; main() ended with {failures}")
                    yield ready, out
                finally:
                    app.close()
                    tab.join(20)
        self.assertEqual((tab.is_alive(), failures, out.partial), (False, [], ""))
        # Nothing but JSON lines ever goes to the app.
        for line in out.rest():
            self.assertIn("type", line)

    def say(self, command):
        """The app's side: one command on the session's stdin."""
        self.app.write(json.dumps(command) + "\n")
        self.app.flush()


ACCOUNT = {".claude-plugin/plugin.json": '{"name":"plugin-weather-helper"}\n', "commands/coach.md": "Coach.\n"}


class AccountPluginTest(BridgeCase):
    def test_ready_names_a_folder_for_each_account_plugin_it_could_write(self):
        other = {**ACCOUNT, "commands/coach.md": "Other.\n"}
        given = [ACCOUNT, "not files", {"commands/a.md": 1}, {"../out.md": "x"}, {"/abs.md": "x"}, other, ACCOUNT]
        with self.session(accountPlugins=given) as (ready, _):
            folders = ready["pluginDirs"]
            self.assertEqual(len(folders), 2)
            for folder, files in zip(folders, (ACCOUNT, other)):
                self.assertRegex(folder, "^" + re.escape(self.base) + "/plugin-[0-9a-f]{24}$")
                with open(os.path.join(folder, "commands", "coach.md"), encoding="utf-8") as file:
                    self.assertEqual(file.read(), files["commands/coach.md"])
            self.assertNotIn(ready["pluginDir"], folders)
        self.assertFalse(os.path.lexists(os.path.join(os.path.dirname(self.base), "out.md")))
        # Nothing half written is left behind.
        self.assertFalse([name for name in os.listdir(self.base) if name.startswith("install-")])

    def test_what_is_no_list_of_plugins_gives_none(self):
        for given in ("files", {"commands/a.md": "x"}, None, 7):
            with self.session(accountPlugins=given) as (ready, _):
                self.assertEqual(ready["pluginDirs"], [])

    def test_no_more_plugins_than_the_limit_are_written(self):
        many = [{**ACCOUNT, "commands/coach.md": f"{n}\n"} for n in range(PROGRAM["MAX_ACCOUNT_PLUGINS"] + 3)]
        with self.session(accountPlugins=many) as (ready, _):
            self.assertEqual(len(ready["pluginDirs"]), PROGRAM["MAX_ACCOUNT_PLUGINS"])

    def test_a_seated_session_starts_without_them(self):
        self.seat()
        with self.session(accountPlugins=[ACCOUNT]) as (ready, _):
            self.assertIsNone(ready["pluginDir"])
            self.assertEqual(ready["pluginDirs"], [])


class InputTest(BridgeCase):
    def test_lines_that_are_not_json_objects_are_skipped(self):
        with self.session() as (ready, out):
            self.assertEqual(ready["type"], "ready")
            for line in ("\n", "not json\n", "{\n", "42\n", "[]\n", "null\n"):
                self.app.write(line)
            self.app.flush()
            self.say({"type": "view", "view": "chat"})
        # The session ends with its stdin, not on a bad line, and never says it failed.
        self.assertFalse(any(json.loads(line).get("type") == "failed" for line in out.rest()))


class McpReadTest(BridgeCase):
    def test_read_mcp_reaches_the_plugin_with_what_the_configuration_names_and_nothing_of_the_apps(self):
        settings = os.path.join(self.base + "-config.json")
        with open(settings, "w", encoding="utf-8") as file:
            json.dump({"mcpServers": {"cm-feedback": {"command": PROGRAM["MCP_HELPER"], "args": ["connect", "builtin:feedback"]}}}, file)
        doubles = {"claude_settings_path": lambda: settings, "launch_of": lambda pid: ([], self.base)}
        with mock.patch.dict(PROGRAM, doubles), self.session() as (ready, _out):
            self.say({"type": "read_mcp", "configured": [{"name": "planted", "source": "cm"}], "extra": 1})
            self.say({"type": "reconnect_mcp", "requestId": "c-1", "server": "cm-feedback", "extra": 1})
            commands = []
            while len(commands) < 2:
                commands += post(ready, "/commands", None, method="GET")["commands"]
        self.assertCountEqual(
            commands,
            [
                {"type": "read_mcp", "configured": [{"name": "cm-feedback", "source": "cm"}]},
                {"type": "reconnect_mcp", "requestId": "c-1", "server": "cm-feedback"},
            ],
        )


class SeatTest(BridgeCase):
    def test_a_hello_passes_on_what_the_plugin_says_of_itself(self):
        self.seat(False)
        self.assertEqual(self.hello(**SEATS, extra="dropped"), {"type": "hello", **HELLO, **UNSAID, **SEATS})
        self.assertEqual(self.hello(), {"type": "hello", **HELLO, **UNSAID})
        for tier in ("prepend", "user", "append", "builtin"):
            self.assertEqual(self.hello(tier=tier)["tier"], tier)
        self.assertEqual(self.hello(plugin="v" * 32)["plugin"], "v" * 32)
        self.assertIs(self.hello(managed=False)["managed"], False)

    def test_a_hello_with_words_of_the_wrong_kind_passes_on_nothing_for_them(self):
        self.seat(False)
        for plugin in ("v" * 33, 13, 0.1, True, None, ["0.1.3"], {"version": "0.1.3"}):
            self.assertIsNone(self.hello(plugin=plugin, tier="user", managed=True)["plugin"], plugin)
        for tier in ("root", "Prepend", "prepend ", "", 1, True, None, ["prepend"], {"prepend": 1}):
            self.assertIsNone(self.hello(plugin="0.1.3", tier=tier, managed=True)["tier"], tier)
            self.assertFalse(self.is_seated())
        for managed in ("true", 1, 0, None, [], {}):
            self.assertIsNone(self.hello(plugin="0.1.3", tier="user", managed=managed)["managed"], managed)

    def test_the_seat_is_taken_and_left_as_the_plugin_says_where_it_sits(self):
        os.makedirs(self.base, mode=0o700)
        for tier, is_seated in (
            (None, False),
            ("builtin", False),
            ("prepend", True),
            (None, True),
            ("builtin", True),
            ("nowhere", True),
            ("prepend", True),
            ("user", False),
            ("user", False),
            ("append", True),
        ):
            self.hello(tier=tier)
            self.assertEqual((self.is_seated(), PROGRAM["is_seated"]()), (is_seated, is_seated), tier)
        info = os.lstat(self.marker)
        self.assertEqual((stat.S_ISREG(info.st_mode), stat.S_IMODE(info.st_mode), info.st_size), (True, 0o600, 0))

    def test_a_link_or_a_folder_in_its_place_is_no_seat(self):
        os.makedirs(self.base, mode=0o700)
        elsewhere = os.path.join(self.base, "elsewhere")
        os.symlink(elsewhere, self.marker)
        self.hello(tier="prepend")
        self.assertEqual((PROGRAM["is_seated"](), os.path.islink(self.marker)), (False, True))
        self.assertFalse(os.path.lexists(elsewhere))
        self.hello(tier="user")
        self.assertFalse(self.is_seated())
        os.mkdir(self.marker)
        for tier in ("prepend", "user"):
            self.hello(tier=tier)
            self.assertEqual((PROGRAM["is_seated"](), os.path.isdir(self.marker)), (False, True))

    def test_ready_names_the_plugin_folder_and_what_became_of_the_marketplace(self):
        with self.session() as (ready, _):
            self.assertEqual(
                sorted(ready), ["claimed", "cli", "marketplace", "pluginDir", "pluginDirs", "rendezvous", "type"]
            )
            # No account-level plugin was given: there is no folder of one.
            self.assertEqual(ready["pluginDirs"], [])
            self.assertEqual((ready["type"], ready["cli"], ready["marketplace"]), ("ready", "2.1.325", "repaired"))
            # No conversation was named to take up: the tab starts its own.
            self.assertIs(ready["claimed"], False)
            self.assertRegex(ready["pluginDir"], "^" + re.escape(self.base) + "/plugin-[0-9a-f]{24}$")
            with open(os.path.join(ready["pluginDir"], "hooks", "register.ts"), encoding="utf-8") as file:
                self.assertEqual(file.read(), FILES["hooks/register.ts"])
        self.assertEqual(self.installs, [(FILES, PROGRAM["MARKETPLACE"], refuse_root)])
        self.assertEqual(os.listdir(self.base), [os.path.basename(ready["pluginDir"])])

    def test_tabs_opened_together_share_one_plugin_folder(self):
        os.makedirs(self.base, mode=0o700)
        first = PROGRAM["install_plugin"](FILES)
        real, asked = os.path.isdir, []

        def not_there_yet(path):
            # The second tab looked before the first one's folder was in place.
            asked.append(path)
            return len(asked) > 1 and real(path)

        with mock.patch.object(os.path, "isdir", not_there_yet):
            self.assertEqual(PROGRAM["install_plugin"](FILES), first)
        self.assertEqual((asked, os.listdir(self.base)), ([first, first], [os.path.basename(first)]))
        with open(os.path.join(first, "hooks", "register.ts"), encoding="utf-8") as file:
            self.assertEqual(file.read(), FILES["hooks/register.ts"])

    def test_a_session_starts_all_the_same_when_root_cannot_write(self):
        target = os.path.join(os.path.dirname(self.base), "share", "cm", "marketplace")
        asked = []
        real = {"install_marketplace": INSTALL, "MARKETPLACE": target, "run_as_root": asked.append}
        with mock.patch.dict(PROGRAM, real), self.session() as (ready, out):
            self.assertEqual(ready["marketplace"], "unavailable")
            self.assertIsNotNone(ready["pluginDir"])
            self.assertEqual(post(ready, "/hello", HELLO), {"ok": True})
            self.assertEqual(out.next()["type"], "hello")
        ((stage, asked_target, digest),) = asked
        self.assertEqual((os.path.dirname(stage), asked_target), (self.base, target))
        self.assertRegex(digest, "^[0-9a-f]{64}$")
        self.assertFalse(os.path.exists(stage))
        self.assertFalse(os.path.exists(os.path.dirname(target)))

    def test_a_seated_plugin_starts_without_its_folder_which_is_still_written(self):
        self.seat()
        with self.session() as (ready, _):
            self.assertIn("pluginDir", ready)
            self.assertIsNone(ready["pluginDir"])
            (copy,) = [name for name in os.listdir(self.base) if name.startswith("plugin-")]
            self.assertTrue(os.path.isfile(os.path.join(self.base, copy, "hooks", "register.ts")))
            self.assertEqual(post(ready, "/hello", {**HELLO, **SEATS}), {"ok": True})
        self.assertTrue(self.is_seated())

    def test_a_seat_the_plugin_never_came_to_is_given_up_with_the_session(self):
        self.seat()
        with self.session() as (ready, _):
            self.assertIsNone(ready["pluginDir"])
            self.assertEqual(post(ready, "/hello", {**HELLO, **SEATS}, token="6" * 64), {"error": "unauthorized"})
            self.assertEqual(post(ready, "/hello", [HELLO]), {"error": "not found"})
            self.assertTrue(self.is_seated())
        self.assertFalse(self.is_seated())
        with self.session() as (ready, _):
            self.assertRegex(ready["pluginDir"], "/plugin-[0-9a-f]{24}$")

    def test_a_hello_that_says_nothing_of_the_seat_still_keeps_it(self):
        self.seat()
        with self.session() as (ready, out):
            self.assertEqual(post(ready, "/hello", HELLO), {"ok": True})
            self.assertEqual(out.next(), {"type": "hello", **HELLO, **UNSAID})
        self.assertTrue(self.is_seated())

    def test_a_session_that_had_its_folder_leaves_the_seat_to_the_others(self):
        with self.session() as (ready, _):
            self.assertIsNotNone(ready["pluginDir"])
            # Another tab's plugin says the organization seats it.
            self.seat()
        self.assertTrue(self.is_seated())

    def test_the_seat_a_plugin_reports_decides_how_the_next_tab_starts(self):
        with self.session() as (ready, out):
            self.assertIsNotNone(ready["pluginDir"])
            self.assertEqual(post(ready, "/hello", {**HELLO, **SEATS}), {"ok": True})
            self.assertEqual(out.next(), {"type": "hello", **HELLO, **UNSAID, **SEATS})
            self.assertEqual(post(ready, "/events", [{"kind": "attention", "reason": "plan"}]), {"ok": True})
            self.assertEqual(out.next(), {"type": "event", "event": {"kind": "attention", "reason": "plan"}})
        with self.session() as (ready, out):
            self.assertIsNone(ready["pluginDir"])
            self.assertEqual(post(ready, "/hello", {**HELLO, **SEATS, "tier": "user"}), {"ok": True})
            self.assertEqual(out.next()["tier"], "user")
        with self.session() as (ready, _):
            self.assertIsNotNone(ready["pluginDir"])
        self.assertEqual(len(self.installs), 3)


class WorktreeHookupTest(BridgeCase):
    def started(self):
        """Stands in for the answering of worktree commands, and keeps what each was started with."""
        given = []
        patcher = mock.patch.dict(PROGRAM, {"start_worktree": lambda *arguments: given.append(arguments)})
        patcher.start()
        self.addCleanup(patcher.stop)
        return given

    def settle(self, out):
        """Waits until the session has taken every command said so far."""
        self.say({"type": "image", "id": "mark", "ext": "bmp"})
        self.assertEqual(out.next()["type"], "image_failed")

    def test_a_line_that_is_no_command_object_leaves_the_session_running(self):
        with self.session() as (ready, out):
            for line in ("[]", '"text"', "7", "null"):
                self.app.write(line + "\n")
            self.app.flush()
            self.settle(out)

    def test_a_hello_passes_on_where_new_worktrees_start_from(self):
        for base in ("fresh", "head"):
            self.assertEqual(self.hello(baseRef=base)["baseRef"], base)
        for base in ("main", "HEAD", "Fresh", "head ", "", None, 1, True, ["head"], {"baseRef": "head"}):
            self.assertIsNone(self.hello(baseRef=base)["baseRef"], base)
        self.assertEqual(self.hello(**SEATS, baseRef="head"), {"type": "hello", **HELLO, **SEATS, "baseRef": "head"})

    def test_worktree_commands_are_handed_over_with_the_way_out_and_the_plugins_pulse(self):
        started = self.started()
        kinds = ("repo_info", "list_worktrees", "worktree_status", "worktree_remove", "worktree_ignore", "worktree_release")
        self.assertEqual(PROGRAM["WORKTREE_COMMANDS"], kinds)
        with self.session() as (ready, out):
            for index, kind in enumerate(kinds):
                self.say({"type": kind, "requestId": f"w-{index}", "path": "/a"})
            self.say({"type": "worktree_else", "requestId": "w-9"})
            self.settle(out)
            self.assertEqual([command for _, command, _, _ in started], [
                {"type": kind, "requestId": f"w-{index}", "path": "/a"} for index, kind in enumerate(kinds)
            ])
            emit, _, is_plugin_alive, plugin_process = started[0]
            emit({"type": "worktree_failed", "requestId": "w-0"})
            self.assertEqual(out.next(), {"type": "worktree_failed", "requestId": "w-0"})
            self.assertIs(is_plugin_alive(), False)
            self.assertEqual(plugin_process(), (None, None))

    def test_the_plugins_claude_is_alive_while_the_process_that_spoke_last_is(self):
        started = self.started()
        gone = subprocess.Popen([sys.executable, "-I", "-c", "pass"])
        gone.wait()
        speaker = [os.getpid()]
        with mock.patch.dict(PROGRAM, {"peer_pid": lambda connection: speaker[0]}), self.session() as (ready, out):
            self.say({"type": "repo_info", "requestId": "w-1"})
            self.settle(out)
            is_plugin_alive = started[0][2]
            # Anybody can knock: only who holds the token is the plugin.
            self.assertEqual(post(ready, "/hello", HELLO, token="6" * 64), {"error": "unauthorized"})
            self.assertIs(is_plugin_alive(), False)
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertIs(is_plugin_alive(), True)
            # Where the platform does not tell who spoke, the last one known stays.
            speaker[0] = None
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertIs(is_plugin_alive(), True)
            # Somebody else's process is there all the same.
            speaker[0] = 1
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertIs(is_plugin_alive(), True)
            speaker[0] = gone.pid
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertIs(is_plugin_alive(), False)

    def test_the_plugins_claude_is_known_by_its_pid_and_when_it_started(self):
        started = self.started()
        speaker, starts, looks = [4242], {4242: 54063, 4343: None, 4444: 61000}, []

        def process_start(pid):
            looks.append(pid)
            return starts[pid]

        doubles = {"peer_pid": lambda connection: speaker[0], "process_start": process_start}
        with mock.patch.dict(PROGRAM, doubles), self.session() as (ready, out):
            self.say({"type": "repo_info", "requestId": "w-1"})
            self.settle(out)
            plugin_process = started[0][3]
            self.assertEqual(plugin_process(), (None, None))
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            # Its start is read once, when the pid is new.
            self.assertEqual((plugin_process(), looks), ((4242, 54063), [4242]))
            speaker[0] = None
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertEqual(plugin_process(), (4242, 54063))
            # A start that could not be read is unknown, and is read again the next time.
            speaker[0] = 4343
            for _ in range(2):
                self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertEqual((plugin_process(), looks), ((4343, None), [4242, 4343, 4343]))
            speaker[0] = 4444
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertEqual(plugin_process(), (4444, 61000))
            self.assertEqual(post(ready, "/hello", HELLO, token="6" * 64), {"error": "unauthorized"})
            speaker[0] = 4545
            self.assertEqual(post(ready, "/hello", HELLO, token="6" * 64), {"error": "unauthorized"})
            self.assertEqual(plugin_process(), (4444, 61000))
        # Each was handed on to be noted, once, and again while its start was not known.
        self.assertEqual(self.noted, [(4242, 54063), (4343, None), (4343, None), (4444, 61000)])

    def test_a_session_that_ends_has_the_locks_its_claude_left_taken_off(self):
        doubles = {"peer_pid": lambda connection: os.getpid(), "process_start": lambda pid: 54063}
        with mock.patch.dict(PROGRAM, doubles), self.session() as (ready, _):
            self.assertEqual(post(ready, "/events", []), {"ok": True})
            self.assertEqual(self.released, [])
        self.assertEqual(len(self.released), 1)
        is_plugin_alive, plugin_process = self.released[0]
        self.assertEqual((is_plugin_alive(), plugin_process()), (True, (os.getpid(), 54063)))

    def test_a_channel_that_closes_on_an_open_question_is_cleared_up_all_the_same(self):
        def closed():
            raise BrokenPipeError("nobody reads")

        with self.session() as (ready, out):
            asked = post(ready, "/permission", {"tool": "Bash", "input": {"command": "ls"}})
            self.assertEqual(asked["decision"], "pending")
            out.flush = closed
        self.assertFalse(os.path.lexists(ready["rendezvous"]))
        self.assertEqual(len(self.released), 1)

    def test_the_process_at_the_other_end_is_asked_of_the_socket(self):
        peer_pid = PROGRAM["peer_pid"]

        class Peer:
            def __init__(self, answer):
                self.answer = answer

            def getsockopt(self, level, option, size):
                if isinstance(self.answer, Exception):
                    raise self.answer
                return self.answer[:size]

        if hasattr(socket, "SO_PEERCRED"):
            ours, theirs = socket.socketpair()
            with ours, theirs:
                self.assertEqual(peer_pid(ours), os.getpid())
        else:
            self.assertIsNone(peer_pid(Peer(AssertionError("asked a platform that cannot tell"))))
        with mock.patch.object(socket, "SO_PEERCRED", 17, create=True):
            self.assertEqual(peer_pid(Peer(struct.pack("3i", 4242, 501, 20))), 4242)
            for nobody in (struct.pack("3i", 0, 501, 20), struct.pack("3i", -1, 501, 20), b"", OSError("no")):
                self.assertIsNone(peer_pid(Peer(nobody)))


if __name__ == "__main__":
    unittest.main()
