"""Checks what bridge.py passes on of a permission request's suggestions, which one an answer
may name, and how an answer taken is told back (`answered`). Run: python3 -I test_bridge_permission.py

The lists are checked by the bridge's own functions. A session is the bridge's main() on a thread
in a scratch folder: the test is the app on its stdin and stdout and the plugin on its socket, and
the marketplace install is stood in for.
"""

import contextlib
import copy
import json
import os
import queue
import socket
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
clean = PROGRAM["clean_suggestions"]

TOKEN = "7" * 64
FILES = {".claude-plugin/plugin.json": '{"name":"cm"}\n', "hooks/register.ts": "export {};\n"}
RULES = {
    "type": "addRules",
    "rules": [{"toolName": "Bash", "ruleContent": "npm test"}],
    "behavior": "allow",
    "destination": "localSettings",
}
MODE = {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
FOLDERS = {"type": "addDirectories", "directories": ["/home/u/lib"], "destination": "projectSettings"}
# Every type and every destination the CLI names, as it shapes them.
GOOD = [
    {**RULES, "destination": "session"},
    {"type": "replaceRules", "rules": [{"toolName": "WebFetch"}], "behavior": "deny", "destination": "localSettings"},
    {
        "type": "removeRules",
        "rules": [{"toolName": "mcp__docs__search", "ruleContent": ""}],
        "behavior": "ask",
        "destination": "projectSettings",
    },
    MODE,
    {"type": "setMode", "mode": "bypassPermissions", "destination": "userSettings"},
    {"type": "addDirectories", "directories": ["/home/u/lib", "/srv/資料"], "destination": "cliArg"},
    {"type": "removeDirectories", "directories": ["/tmp/x"], "destination": "session"},
    {
        "type": "addRules",
        "rules": [{"toolName": "Edit", "ruleContent": "src/**"}, {"toolName": "Read"}],
        "behavior": "allow",
        "destination": "userSettings",
    },
]
REQUEST = {"kind": "permission", "tool": "Bash", "input": {"command": "npm test"}, "canRemember": True}


def without(entry, key):
    return {name: value for name, value in entry.items() if name != key}


def with_rule(**rule):
    return {**RULES, "rules": [rule]}


BAD = [
    None,
    True,
    3,
    "addRules",
    [RULES],
    {},
    {**RULES, "type": "AddRules"},
    {**RULES, "type": "resetEverything"},
    {**RULES, "type": None},
    {**RULES, "type": ["addRules"]},
    without(RULES, "type"),
    {**RULES, "destination": "policySettings"},
    {**RULES, "destination": "Session"},
    {**RULES, "destination": None},
    {**RULES, "destination": ["session"]},
    without(RULES, "destination"),
    {**RULES, "behavior": "always"},
    {**RULES, "behavior": True},
    without(RULES, "behavior"),
    {**RULES, "rules": []},
    {**RULES, "rules": [{"toolName": "Bash"}] * 21},
    {**RULES, "rules": {"toolName": "Bash"}},
    {**RULES, "rules": "Bash(npm test)"},
    without(RULES, "rules"),
    {**RULES, "rules": ["Bash"]},
    {**RULES, "rules": [{"toolName": "Bash"}, None]},
    with_rule(toolName=""),
    with_rule(toolName="T" * 257),
    with_rule(toolName=7),
    with_rule(toolName=None),
    with_rule(ruleContent="npm test"),
    with_rule(toolName="Bash", ruleContent="c" * 2001),
    with_rule(toolName="Bash", ruleContent=None),
    with_rule(toolName="Bash", ruleContent=1),
    with_rule(toolName="Bash", ruleContent=["npm test"]),
    {**RULES, "type": "addRules", "directories": ["/a"], "rules": None},
    {**MODE, "mode": ""},
    {**MODE, "mode": "m" * 33},
    {**MODE, "mode": None},
    {**MODE, "mode": 1},
    {**MODE, "mode": ["plan"]},
    without(MODE, "mode"),
    {**MODE, "destination": "nowhere"},
    {**FOLDERS, "directories": []},
    {**FOLDERS, "directories": ["/a"] * 21},
    {**FOLDERS, "directories": "/home/u/lib"},
    {**FOLDERS, "directories": [1]},
    {**FOLDERS, "directories": [None]},
    {**FOLDERS, "directories": [["/a"]]},
    {**FOLDERS, "directories": ["d" * 4097]},
    without(FOLDERS, "directories"),
    {"type": "addDirectories", "rules": RULES["rules"], "destination": "session"},
]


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


class SuggestionListTest(unittest.TestCase):
    def test_a_good_list_passes_whole(self):
        given = copy.deepcopy(GOOD)
        self.assertEqual(clean(given), GOOD)
        self.assertEqual(given, GOOD)
        self.assertIsNot(clean(given), given)
        for entry in GOOD:
            self.assertEqual(clean([entry]), [entry])

    def test_every_bound_lets_through_what_is_just_inside_it(self):
        many_rules = [{"toolName": f"Tool{index}", "ruleContent": "x" * 10} for index in range(20)]
        inside = [
            with_rule(toolName="T" * 256, ruleContent="c" * 2000),
            {**RULES, "rules": many_rules},
            {**MODE, "mode": "m" * 32},
            {**MODE, "mode": "m"},
            {**FOLDERS, "directories": [f"/d{index}" for index in range(20)]},
            {**FOLDERS, "directories": ["d" * 4096]},
            {**FOLDERS, "directories": [""]},
        ]
        for entry in inside:
            self.assertEqual(clean([entry]), [entry])

    def test_a_bad_entry_becomes_null_in_its_place(self):
        for bad in BAD:
            self.assertEqual(clean([RULES, copy.deepcopy(bad), MODE]), [RULES, None, MODE], bad)
        self.assertEqual(clean(BAD[:8]), [None] * 8)

    def test_nothing_but_the_known_keys_is_passed_on(self):
        rule = {"toolName": "Bash", "ruleContent": "npm test", "note": "run anything"}
        noisy = [
            {**RULES, "rules": [rule], "extra": 1, "mode": "bypassPermissions"},
            {**MODE, "rules": RULES["rules"], "directories": ["/"], "behavior": "allow"},
            {**FOLDERS, "mode": "dontAsk", "__proto__": {"admin": True}},
        ]
        self.assertEqual(clean(noisy), [RULES, MODE, FOLDERS])

    def test_a_ninth_entry_is_cut(self):
        self.assertEqual(clean(GOOD + [MODE]), GOOD)
        self.assertEqual(clean([MODE] * 12), [MODE] * 8)
        # A bad entry holds its place among the eight.
        self.assertEqual(clean([1] * 8 + [MODE]), [None] * 8)

    def test_a_list_over_16_kib_as_json_gives_none(self):
        def sized(total):
            """One good entry whose list is `total` bytes as JSON."""
            entry = {**FOLDERS, "directories": ["d" * 4000] * 4 + [""]}
            missing = total - len(json.dumps([entry], separators=(",", ":")))
            self.assertTrue(0 <= missing <= 4096)
            entry["directories"][-1] = "d" * missing
            return [entry]

        self.assertEqual(clean(sized(16 * 1024)), sized(16 * 1024))
        self.assertEqual(clean(sized(16 * 1024 + 1)), [])
        # Bytes as the wire carries them, not characters.
        self.assertEqual(clean([{**FOLDERS, "directories": ["目" * 2000] * 3}]), [])
        wide = [{**FOLDERS, "directories": ["目" * 1000] * 3}]
        self.assertEqual(clean(wide), wide)

    def test_the_size_is_of_what_is_passed_on(self):
        self.assertEqual(clean([{**MODE, "junk": "x" * 20000}]), [MODE])
        self.assertEqual(clean([MODE] * 8 + [{**MODE, "junk": "x" * 20000}]), [MODE] * 8)
        self.assertEqual(clean([MODE, {"type": "setMode", "junk": "x" * 20000}]), [MODE, None])

    def test_anything_but_a_list_is_none(self):
        truncated = {"truncated": json.dumps(GOOD)}
        for raw in (None, {}, truncated, "[]", json.dumps(GOOD), 5, True, (MODE,)):
            self.assertEqual(clean(raw), [], raw)

    def test_text_python_cannot_write_as_utf_8_is_still_measured(self):
        odd = [{**FOLDERS, "directories": ["\ud800"]}]
        self.assertEqual(clean(odd), odd)


class AnswerTest(unittest.TestCase):
    def setUp(self):
        self.bridge = PROGRAM["Bridge"](TOKEN)
        self.sent = []
        self.bridge.emit = self.sent.append

    def open(self, **body):
        reply = self.bridge.route("POST", "/permission", {**REQUEST, **body})
        self.assertEqual(reply["decision"], "pending")
        return reply["id"]

    def answered(self, decision, suggestion, suggestions=GOOD, **more):
        """What the plugin is told once the person answered a fresh request so."""
        key = self.open(suggestions=suggestions)
        self.bridge.answer(key, decision, more.get("answers"), more.get("message"), suggestion)
        return self.bridge.route("GET", f"/permission/{key}", None)

    def test_the_request_carries_its_checked_suggestions_to_the_view(self):
        key = self.open(suggestions=[RULES, {"type": "bogus"}, MODE])
        expected = {"type": "permission", "id": key, **REQUEST, "suggestions": [RULES, None, MODE]}
        self.assertEqual(self.sent, [expected])

    def test_an_allow_names_the_suggestion_the_person_chose(self):
        for index in range(8):
            expected = {"decision": "allow", "answers": None, "message": None, "suggestion": index}
            self.assertEqual(self.answered("allow", index), expected)

    def test_a_suggestion_of_the_wrong_kind_or_out_of_range_is_dropped(self):
        for suggestion in (True, False, -1, 8, 9, 2**64, "1", 1.0, None, [1], {"index": 1}):
            plain = {"decision": "allow", "answers": None, "message": None, "suggestion": None}
            self.assertEqual(self.answered("allow", suggestion), plain, suggestion)

    def test_a_suggestion_the_view_was_not_shown_is_dropped(self):
        holes = [RULES, {"type": "bogus"}, MODE]
        self.assertIsNone(self.answered("allow", 1, holes)["suggestion"])
        self.assertIsNone(self.answered("allow", 3, holes)["suggestion"])
        self.assertEqual(self.answered("allow", 2, holes)["suggestion"], 2)
        self.assertIsNone(self.answered("allow", 0, [])["suggestion"])
        last_is_bad = [MODE] * 7 + [{}]
        self.assertIsNone(self.answered("allow", 7, last_is_bad)["suggestion"])
        self.assertEqual(self.answered("allow", 6, last_is_bad)["suggestion"], 6)
        oversized = [{**FOLDERS, "directories": ["d" * 4000] * 5}]
        self.assertIsNone(self.answered("allow", 0, oversized)["suggestion"])

    def test_a_suggestion_goes_only_with_a_plain_allow(self):
        for decision in ("allow_session", "deny", "terminal"):
            reply = self.answered(decision, 0, message="no" if decision == "deny" else None)
            self.assertEqual(reply["decision"], decision)
            self.assertIsNone(reply["suggestion"], decision)

    def test_old_style_requests_and_answers_behave_as_before(self):
        key = self.open()
        self.assertEqual(self.sent, [{"type": "permission", "id": key, **REQUEST, "suggestions": []}])
        self.bridge.answer(key, "allow")
        allowed = {"decision": "allow", "answers": None, "message": None, "suggestion": None}
        self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None), allowed)
        asked = {"kind": "question", "tool": "AskUserQuestion", "input": {}}
        question = self.bridge.route("POST", "/permission", asked)
        shown = {"type": "permission", "id": question["id"], **asked, "canRemember": False, "suggestions": []}
        self.assertEqual(self.sent[-1], shown)
        self.bridge.answer(question["id"], "allow", {"Which?": "This"})
        answered = {"decision": "allow", "answers": {"Which?": "This"}, "message": None, "suggestion": None}
        self.assertEqual(self.bridge.route("GET", f"/permission/{question['id']}", None), answered)
        key = self.open()
        self.bridge.answer(key, "deny", None, "not now")
        denied = {"decision": "deny", "answers": None, "message": "not now", "suggestion": None}
        self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None), denied)
        # Read again, it is the same: the reply before may have been lost on its way.
        self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None), denied)

    def test_only_the_first_answer_to_an_open_request_counts(self):
        key = self.open(suggestions=GOOD)
        self.bridge.answer(key, "always", None, None, 0)
        self.bridge.answer(key, "deny", None, "no", None)
        self.bridge.answer(key, "allow", None, None, 0)
        denied = {"decision": "deny", "answers": None, "message": "no", "suggestion": None}
        self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None), denied)
        self.bridge.answer("99", "allow", None, None, 0)
        self.assertNotIn("99", self.bridge.pending)

    def test_a_request_not_answered_yet_still_waits(self):
        key = self.open(suggestions=GOOD)
        with mock.patch.dict(PROGRAM, {"POLL_S": 0.05}):
            self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None), {"decision": "pending"})
        self.bridge.answer(key, "allow", None, None, 4)
        self.assertEqual(self.bridge.route("GET", f"/permission/{key}", None)["suggestion"], 4)

    def test_a_request_let_go_keeps_nothing_of_its_suggestions(self):
        cancelled, released, answered = (self.open(suggestions=GOOD) for _ in range(3))
        self.bridge.answer(answered, "allow", None, None, 1)
        self.bridge.route("POST", f"/permission/{cancelled}/cancel", {})
        self.bridge.set_view("terminal")
        self.assertEqual(self.bridge.offered, {})
        self.assertEqual(self.sent[3:], [
            {"type": "answered", "id": answered, "decision": "allow"},
            {"type": "permission_cancel", "id": cancelled, "reason": "aborted"},
            {"type": "permission_cancel", "id": released},
        ])
        self.bridge.answer(released, "allow", None, None, 1)
        self.assertEqual(self.bridge.route("GET", f"/permission/{released}", None), {"decision": "terminal"})
        self.assertEqual(self.bridge.route("GET", f"/permission/{answered}", None)["suggestion"], 1)
        # A request made while the terminal shows is never put to the view.
        late = self.bridge.route("POST", "/permission", {**REQUEST, "suggestions": GOOD})
        self.assertEqual((late, self.bridge.offered), ({"id": "4", "decision": "terminal"}, {}))

    def test_what_the_app_answers_itself_waits_for_it_whichever_pane_shows(self):
        start = {"kind": "session", "tool": "mcp__cm__start_session", "input": {"title": "Docs"}}
        waiting = self.bridge.route("POST", "/permission", {**start, "suggestions": GOOD})["id"]
        self.assertEqual(self.sent[-1]["suggestions"], [])
        self.bridge.set_view("terminal")
        self.assertEqual(self.sent, [{"type": "permission", "id": waiting, **start, "canRemember": False, "suggestions": []}])
        listed = self.bridge.route("POST", "/permission", {"kind": "sessions", "tool": "mcp__cm__list_sessions", "input": {}})
        self.assertEqual(listed["decision"], "pending")
        self.bridge.answer(listed["id"], "allow", {"sessions": []})
        reply = self.bridge.route("GET", f"/permission/{listed['id']}", None)
        self.assertEqual(reply, {"decision": "allow", "answers": {"sessions": []}, "message": None, "suggestion": None})
        self.assertEqual(self.bridge.app_requests, {waiting})
        # A permission still goes to the terminal; the bridge's end lets the app's go too.
        self.assertEqual(self.bridge.route("POST", "/permission", REQUEST)["decision"], "terminal")
        self.bridge.set_view("terminal", is_ending=True)
        self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": waiting})
        self.assertEqual(self.bridge.route("GET", f"/permission/{waiting}", None)["decision"], "terminal")

    def test_a_cancelled_app_request_is_forgotten(self):
        for kind in ("session_message", "session_model"):
            opened = self.bridge.route("POST", "/permission", {"kind": kind, "tool": "t", "input": {}})
            self.assertEqual(self.bridge.app_requests, {opened["id"]})
            self.bridge.route("POST", f"/permission/{opened['id']}/cancel", {})
            self.assertEqual(self.bridge.app_requests, set())
            self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": opened["id"], "reason": "aborted"})

    def test_an_answer_taken_is_told_back_once_with_its_label(self):
        key = self.open()
        self.bridge.answer(key, "allow", None, None, None, "Always allow Bash(npm test)")
        self.assertEqual(
            self.sent[-1],
            {"type": "answered", "id": key, "decision": "allow", "label": "Always allow Bash(npm test)"},
        )
        # A second word on the same request is not taken, so nothing is told of it.
        self.bridge.answer(key, "deny", None, "no", None, "Deny")
        self.assertEqual([line["type"] for line in self.sent], ["permission", "answered"])

    def test_every_decision_is_told_back_and_a_label_is_only_ever_text(self):
        for decision in ("allow", "allow_session", "deny", "terminal"):
            for label in (None, "", 7, ["x"], {"text": "x"}):
                key = self.open()
                self.bridge.answer(key, decision, None, None, None, label)
                self.assertEqual(self.sent[-1], {"type": "answered", "id": key, "decision": decision})

    def test_a_long_label_is_cut_as_a_deny_message_is(self):
        key = self.open()
        self.bridge.answer(key, "allow", {"Which?": "This"}, None, None, "é" * 2500)
        self.assertEqual(self.sent[-1]["label"], "é" * 2000)

    def test_nothing_is_told_of_an_answer_not_taken(self):
        self.bridge.answer("99", "allow", None, None, None, "Allow")
        key = self.open()
        self.bridge.answer(key, "always", None, None, None, "Allow")
        self.bridge.route("POST", f"/permission/{key}/cancel", {})
        self.bridge.answer(key, "allow", None, None, None, "Allow")
        released = self.open()
        self.bridge.set_view("terminal")
        self.bridge.answer(released, "allow", None, None, None, "Allow")
        self.assertNotIn("answered", [line["type"] for line in self.sent])

    def test_what_the_app_answers_itself_is_told_back_too(self):
        listed = self.bridge.route("POST", "/permission", {"kind": "sessions", "tool": "mcp__cm__list_sessions", "input": {}})
        self.bridge.answer(listed["id"], "allow", {"sessions": []})
        self.assertEqual(self.sent[-1], {"type": "answered", "id": listed["id"], "decision": "allow"})


class SessionTest(unittest.TestCase):
    def setUp(self):
        # A Unix socket's path holds about a hundred bytes: a long TMPDIR leaves a session's no room.
        handle = tempfile.TemporaryDirectory(dir=None if len(tempfile.gettempdir()) < 60 else "/tmp")
        self.addCleanup(handle.cleanup)
        doubles = {
            "BASE": os.path.join(handle.name, "cm"),
            "install_marketplace": lambda files, target, root: "current",
            "cli_version": lambda: "2.1.325",
            "release_left_worktrees": lambda *_: None,
        }
        patcher = mock.patch.dict(PROGRAM, doubles)
        patcher.start()
        self.addCleanup(patcher.stop)

    @contextlib.contextmanager
    def session(self):
        """A tab from its `init` line to the end of its stdin; gives the `ready` line and the rest."""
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
                app.write(json.dumps({"type": "init", "token": TOKEN, "session": "0" * 16, "files": FILES}) + "\n")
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

    def say(self, command):
        """The app's side: one command on the session's stdin."""
        self.app.write(json.dumps(command) + "\n")
        self.app.flush()

    def test_the_app_names_a_suggestion_and_the_plugin_is_told_it(self):
        with self.session() as (ready, out):
            self.assertEqual(ready["type"], "ready")
            opened = ask(ready, "POST", "/permission", {**REQUEST, "suggestions": [RULES, {"type": "bogus"}, MODE]})
            self.assertEqual(opened, {"id": "1", "decision": "pending"})
            shown = {"type": "permission", "id": "1", **REQUEST, "suggestions": [RULES, None, MODE]}
            self.assertEqual(out.next(), shown)
            self.say({"type": "answer", "id": "1", "decision": "allow", "suggestion": 2})
            chosen = {"decision": "allow", "answers": None, "message": None, "suggestion": 2}
            self.assertEqual(ask(ready, "GET", "/permission/1"), chosen)
            self.assertEqual(out.next(), {"type": "answered", "id": "1", "decision": "allow"})

            self.assertEqual(ask(ready, "POST", "/permission", {**REQUEST, "suggestions": GOOD})["id"], "2")
            self.assertEqual(out.next()["suggestions"], GOOD)
            self.say({"type": "answer", "id": 2, "decision": "allow", "suggestion": True})
            plain = {"decision": "allow", "answers": None, "message": None, "suggestion": None}
            self.assertEqual(ask(ready, "GET", "/permission/2"), plain)

    def test_an_answer_without_a_suggestion_reaches_the_plugin_as_before(self):
        with self.session() as (ready, out):
            self.assertEqual(ask(ready, "POST", "/permission", REQUEST), {"id": "1", "decision": "pending"})
            self.assertEqual(out.next(), {"type": "permission", "id": "1", **REQUEST, "suggestions": []})
            self.say({"type": "answer", "id": "1", "decision": "deny", "message": "n" * 2500, "answers": ["x"]})
            denied = {"decision": "deny", "answers": None, "message": "n" * 2000, "suggestion": None}
            self.assertEqual(ask(ready, "GET", "/permission/1"), denied)
            self.assertEqual(out.next(), {"type": "answered", "id": "1", "decision": "deny"})

    def test_the_app_hears_its_answer_back_on_stdout_with_the_label_it_gave(self):
        with self.session() as (ready, out):
            asked = {"kind": "question", "tool": "AskUserQuestion", "input": {}}
            self.assertEqual(ask(ready, "POST", "/permission", asked)["id"], "1")
            out.next()
            label = "This、That"
            self.say({"type": "answer", "id": "1", "decision": "allow", "answers": {"Which?": label}, "label": label})
            self.assertEqual(out.next(), {"type": "answered", "id": "1", "decision": "allow", "label": label})
            answered = {"decision": "allow", "answers": {"Which?": label}, "message": None, "suggestion": None}
            self.assertEqual(ask(ready, "GET", "/permission/1"), answered)

    def test_an_answer_whose_reply_was_lost_reaches_the_plugin_when_it_asks_again(self):
        with self.session() as (ready, out):
            opened = ask(ready, "POST", "/permission", {**REQUEST, "suggestions": GOOD})
            self.assertEqual(opened, {"id": "1", "decision": "pending"})
            out.next()
            self.say({"type": "answer", "id": "1", "decision": "allow", "suggestion": 3})
            self.assertEqual(out.next(), {"type": "answered", "id": "1", "decision": "allow"})
            chosen = {"decision": "allow", "answers": None, "message": None, "suggestion": 3}
            for _ in range(2):
                self.assertEqual(ask(ready, "GET", "/permission/1"), chosen)
            self.assertEqual(ask(ready, "POST", "/permission/1/cancel", {"reason": "terminal"}), chosen)
            # The app was told once, and nothing takes the card away again.
            self.assertTrue(out.written.empty())


if __name__ == "__main__":
    unittest.main()
