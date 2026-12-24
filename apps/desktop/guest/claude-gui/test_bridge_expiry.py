"""Checks what bridge.py does with a card nobody waits for any more: the plugin takes it back as
its hook's time runs out (`expired`), or stops asking because its hook was skipped, failed or its
`claude` ended, and the bridge withdraws it by itself. An answer that comes after is refused
(`answer_refused`), never taken. And with an answer whose reply was lost on its way: the plugin
gets it again for a while. Run: python3 -I test_bridge_expiry.py
"""

import json
import os
import queue
import sys
import threading
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

TOKEN = "7" * 64
QUESTION = {"kind": "question", "tool": "AskUserQuestion", "input": {"questions": []}}
PERMISSION = {"kind": "permission", "tool": "Bash", "input": {"command": "ls"}, "canRemember": False}
ALLOWED = {"decision": "allow", "answers": None, "message": None, "suggestion": None}


class CardTest(unittest.TestCase):
    """A bridge on its own: the test is the plugin that asks, and `sent` is what the app is told."""

    def setUp(self):
        self.bridge = PROGRAM["Bridge"](TOKEN)
        self.sent = []
        self.bridge.emit = self.sent.append

    def open(self, body=PERMISSION):
        reply = self.bridge.route("POST", "/permission", dict(body))
        self.assertEqual(reply["decision"], "pending")
        return reply["id"]

    def poll(self, key, wait_ms=0):
        return self.bridge.route("GET", f"/permission/{key}", None, f"wait={wait_ms}")

    def cancel(self, key, body):
        return self.bridge.route("POST", f"/permission/{key}/cancel", body)

    def kinds(self):
        return [line["type"] for line in self.sent]

    def watch(self, *times):
        """Runs the bridge's own watch: it starts at the first of these times and looks at the rest."""
        naps = [None] * (len(times) - 1) + [RuntimeError("stop")]
        with mock.patch.object(PROGRAM["time"], "monotonic", mock.Mock(side_effect=times)), mock.patch.object(
            PROGRAM["time"], "sleep", mock.Mock(side_effect=naps)
        ):
            with self.assertRaises(RuntimeError):
                self.bridge.watch()


class ExpiryTest(CardTest):
    def test_the_plugin_takes_a_card_back_as_expired(self):
        key = self.open(QUESTION)
        self.assertEqual(self.cancel(key, {"reason": "expired"}), {"ok": True})
        self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": key, "reason": "expired"})
        self.assertEqual(self.poll(key), {"decision": "terminal"})

    def test_an_answer_after_the_card_expired_is_refused_never_taken(self):
        key = self.open(QUESTION)
        self.cancel(key, {"reason": "expired"})
        self.bridge.answer(key, "allow", {"Which?": "This"}, None, None, "This")
        self.assertEqual(self.sent[-1], {"type": "answer_refused", "id": key, "reason": "expired"})
        self.assertNotIn("answered", self.kinds())
        self.assertNotIn(key, self.bridge.pending)

    def test_an_answer_taken_just_before_the_card_expired_goes_back_to_the_plugin(self):
        key = self.open(PERMISSION)
        self.bridge.answer(key, "allow")
        self.assertEqual(self.cancel(key, {"reason": "expired"}), ALLOWED)
        self.assertEqual(self.kinds(), ["permission", "answered"])

    def test_a_stop_still_drops_a_taken_answer_and_says_aborted(self):
        taken = self.open()
        self.bridge.answer(taken, "allow")
        self.assertEqual(self.cancel(taken, {}), {"ok": True})
        waiting = self.open()
        self.cancel(waiting, {"reason": "nonsense"})
        self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": waiting, "reason": "aborted"})
        # A stop is no expiry: a late answer to it is dropped without a word, as before.
        self.bridge.answer(waiting, "allow")
        self.assertEqual(self.sent[-1]["type"], "permission_cancel")

    def test_a_failed_hook_hands_its_card_to_the_terminal(self):
        key = self.open()
        self.cancel(key, {"reason": "terminal"})
        self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": key})

    def test_a_card_the_plugin_stopped_asking_about_expires_by_itself(self):
        key = self.open(QUESTION)
        opened = time.monotonic()
        self.assertEqual(self.bridge.expire_unwatched(opened + 59), [])
        self.assertEqual(self.bridge.expire_unwatched(opened + 61), [key])
        self.assertEqual(self.sent[-1], {"type": "permission_cancel", "id": key, "reason": "expired"})
        self.bridge.answer(key, "deny", None, "no")
        self.assertEqual(self.sent[-1], {"type": "answer_refused", "id": key, "reason": "expired"})
        self.assertEqual(self.bridge.expire_unwatched(opened + 999), [])

    def test_a_card_the_plugin_keeps_asking_about_never_expires(self):
        key = self.open(QUESTION)
        holding = threading.Thread(target=lambda: self.poll(key, 300))
        holding.start()
        time.sleep(0.1)
        # Held right now, however long ago it opened.
        self.assertEqual(self.bridge.expire_unwatched(time.monotonic() + 3600), [])
        holding.join()
        # Asked a moment ago: watched again from then.
        self.assertEqual(self.bridge.expire_unwatched(time.monotonic() + 30), [])
        self.assertIn(key, self.bridge.pending)

    def test_an_answer_to_a_card_nobody_waits_for_expires_it_and_is_refused(self):
        key = self.open(QUESTION)
        with mock.patch.dict(PROGRAM, {"UNWATCHED_S": -1}):
            self.bridge.answer(key, "allow", {"Which?": "This"})
        self.assertEqual(self.sent[1:], [
            {"type": "permission_cancel", "id": key, "reason": "expired"},
            {"type": "answer_refused", "id": key, "reason": "expired"},
        ])
        self.assertNotIn(key, self.bridge.pending)

    def test_an_answer_while_the_plugin_waits_is_taken_as_before(self):
        key = self.open(QUESTION)
        got = []
        holding = threading.Thread(target=lambda: got.append(self.poll(key, 5000)))
        holding.start()
        time.sleep(0.1)
        with mock.patch.dict(PROGRAM, {"UNWATCHED_S": -1}):
            self.bridge.answer(key, "allow", {"Which?": "This"})
        holding.join()
        self.assertEqual(got, [{"decision": "allow", "answers": {"Which?": "This"}, "message": None, "suggestion": None}])
        self.assertEqual(self.kinds(), ["permission", "answered"])

    def test_the_app_and_its_own_requests_expire_too_and_the_bookkeeping_goes(self):
        key = self.open({"kind": "session", "tool": "mcp__cm__start_session", "input": {}})
        self.assertEqual(self.bridge.expire_unwatched(time.monotonic() + 61), [key])
        self.assertEqual(
            (self.bridge.app_requests, self.bridge.offered, self.bridge.asked, self.bridge.waiters),
            (set(), {}, {}, {}),
        )

    def test_a_poll_holds_only_as_long_as_the_plugin_asks(self):
        key = self.open()
        began = time.monotonic()
        self.assertEqual(self.poll(key, 200), {"decision": "pending"})
        self.assertLess(time.monotonic() - began, 5)
        self.assertEqual(PROGRAM["wait_of"]("wait=1500"), 1.5)
        self.assertEqual(PROGRAM["wait_of"]("x=1&wait=0"), 0)
        for query in ("", "wait=", "wait=-1", "wait=1e9", "wait=" + "9" * 12, "wait=abc"):
            self.assertEqual(PROGRAM["wait_of"](query), PROGRAM["POLL_S"], query)

    def test_only_so_many_expired_cards_are_remembered(self):
        with mock.patch.dict(PROGRAM, {"MAX_EXPIRED": 2}):
            keys = [self.open() for _ in range(3)]
            for key in keys:
                self.cancel(key, {"reason": "expired"})
        self.assertEqual(list(self.bridge.expired), keys[1:])

    def test_a_linux_that_stood_still_blames_nobody(self):
        key = self.open(QUESTION)
        self.watch(100.0, 3700.0)
        self.assertIn(key, self.bridge.pending)
        self.assertEqual(self.bridge.asked[key], 3700.0)


class GivenAgainTest(CardTest):
    """The reply that carried an answer may be lost: the plugin asks again and gets the same one."""

    def hand_over(self, at=None):
        """A card the person allowed, its answer read once; `at` is the bridge's clock then."""
        key = self.open(PERMISSION)
        self.bridge.answer(key, "allow")
        clock = time.monotonic if at is None else lambda: at
        with mock.patch.object(PROGRAM["time"], "monotonic", clock):
            self.assertEqual(self.poll(key), ALLOWED)
        return key

    def test_a_second_poll_gets_the_same_answer(self):
        for decision, answers, message in (
            ("allow", {"Which?": "This"}, None),
            ("allow_session", None, None),
            ("deny", None, "not now"),
            ("terminal", None, None),
        ):
            key = self.open(QUESTION)
            self.bridge.answer(key, decision, answers, message)
            given = {"decision": decision, "answers": answers, "message": message, "suggestion": None}
            self.assertEqual([self.poll(key), self.poll(key)], [given, given])

    def test_the_plugin_gets_it_again_when_it_takes_the_card_back(self):
        for reason in ("expired", "terminal"):
            key = self.hand_over()
            self.assertEqual(self.cancel(key, {"reason": reason}), ALLOWED, reason)
        self.assertEqual(self.kinds(), ["permission", "answered"] * 2)

    def test_a_poll_left_behind_does_not_take_it_from_the_next(self):
        key = self.open(PERMISSION)
        got = []
        polls = [threading.Thread(target=lambda: got.append(self.poll(key, 20000))) for _ in range(2)]
        for held in polls:
            held.start()
        deadline = time.monotonic() + 10
        while self.bridge.waiters[key] < 2 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.bridge.answer(key, "allow")
        for held in polls:
            held.join()
        self.assertEqual(got, [ALLOWED, ALLOWED])

    def test_a_stop_forgets_it(self):
        key = self.hand_over()
        self.assertEqual(self.cancel(key, {"reason": "aborted"}), {"ok": True})
        self.assertEqual(self.poll(key), {"decision": "terminal"})
        self.assertEqual(self.kinds(), ["permission", "answered"])

    def test_no_other_card_gets_it(self):
        other = self.open(PERMISSION)
        self.hand_over()
        self.assertEqual(self.poll(other), {"decision": "pending"})
        self.assertEqual(self.cancel(other, {"reason": "expired"}), {"ok": True})
        self.assertEqual(self.poll(other), {"decision": "terminal"})
        self.assertEqual(self.poll("99"), {"decision": "terminal"})

    def test_its_card_is_settled_all_the_same(self):
        key = self.hand_over()
        self.bridge.answer(key, "deny", None, "no", None, "Deny")
        self.assertEqual(self.bridge.expire_unwatched(time.monotonic() + 3600), [])
        self.bridge.set_view("terminal")
        self.assertEqual(self.kinds(), ["permission", "answered"])
        kept = [self.bridge.pending, self.bridge.asked, self.bridge.waiters, self.bridge.offered, self.bridge.expired]
        self.assertEqual(kept, [{}] * 5)
        self.assertEqual(self.poll(key), ALLOWED)

    def test_many_of_them_leave_room_for_a_new_card(self):
        for _ in range(PROGRAM["MAX_PENDING"] + 1):
            self.hand_over()
        # `open` checks that the view is asked, not the terminal.
        self.open(PERMISSION)

    def test_only_so_many_are_kept(self):
        with mock.patch.dict(PROGRAM, {"MAX_GIVEN": 2}):
            first, second, third = (self.hand_over() for _ in range(3))
        self.assertEqual([self.poll(key)["decision"] for key in (first, second, third)], ["terminal", "allow", "allow"])

    def test_it_goes_a_minute_after_it_was_last_handed_over(self):
        key = self.hand_over(at=100.0)
        self.watch(100.0, 110.0, 120.0, 130.0, 140.0, 150.0)
        with mock.patch.object(PROGRAM["time"], "monotonic", lambda: 150.0):
            self.assertEqual(self.poll(key), ALLOWED)
        self.watch(150.0, 160.0, 170.0, 180.0, 190.0, 200.0, 210.0)
        self.assertIn(key, self.bridge.given)
        self.watch(210.0, 220.0)
        self.assertEqual(self.poll(key), {"decision": "terminal"})
        self.assertEqual(self.cancel(key, {"reason": "expired"}), {"ok": True})

    def test_a_linux_that_stood_still_keeps_it(self):
        key = self.hand_over(at=100.0)
        self.watch(100.0, 3700.0, 3705.0)
        self.assertEqual(self.poll(key), ALLOWED)

    def test_the_end_of_the_bridge_drops_them_all(self):
        key = self.hand_over()
        self.bridge.set_view("terminal", is_ending=True)
        self.assertEqual(self.bridge.given, {})
        self.assertEqual(self.poll(key), {"decision": "terminal"})


class Lines:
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


class SessionTest(unittest.TestCase):
    """The bridge's main() as a tab runs it: its own watch withdraws a card the plugin left."""

    def test_a_card_left_by_a_plugin_that_is_gone_is_withdrawn_and_its_answer_refused(self):
        import socket
        import tempfile

        handle = tempfile.TemporaryDirectory(dir=None if len(tempfile.gettempdir()) < 60 else "/tmp")
        self.addCleanup(handle.cleanup)
        doubles = {
            "BASE": os.path.join(handle.name, "cm"),
            "install_marketplace": lambda files, target, root: "current",
            "cli_version": lambda: "2.1.330",
            "start_notes_sweep": lambda: None,
            "release_left_worktrees": lambda *_: None,
            "UNWATCHED_S": 1,
        }
        failures = []

        def run():
            try:
                PROGRAM["main"]()
            except BaseException as error:  # noqa: BLE001
                failures.append(error)

        reader, writer = os.pipe()
        out = Lines()
        with mock.patch.dict(PROGRAM, doubles):
            with os.fdopen(reader, encoding="utf-8") as stdin, os.fdopen(writer, "w", encoding="utf-8") as app:
                with mock.patch.object(sys, "stdin", stdin), mock.patch.object(sys, "stdout", out):
                    tab = threading.Thread(target=run, daemon=True)
                    tab.start()
                    files = {".claude-plugin/plugin.json": '{"name":"cm"}\n'}
                    app.write(json.dumps({"type": "init", "token": TOKEN, "session": "0" * 16, "files": files}) + "\n")
                    app.flush()
                    ready = out.next()
                    with open(ready["rendezvous"], encoding="utf-8") as file:
                        where = json.load(file)
                    body = json.dumps(QUESTION).encode()
                    head = f"POST /permission HTTP/1.1\r\nAuthorization: Bearer {where['token']}\r\n"
                    with socket.socket(socket.AF_UNIX) as plugin:
                        plugin.settimeout(10)
                        plugin.connect(where["socket"])
                        plugin.sendall(f"{head}Content-Length: {len(body)}\r\n\r\n".encode() + body)
                        while plugin.recv(65536):
                            pass
                    self.assertEqual(out.next()["type"], "permission")
                    # The plugin never asks for the answer: within a few seconds the card goes.
                    self.assertEqual(out.next(), {"type": "permission_cancel", "id": "1", "reason": "expired"})
                    app.write(json.dumps({"type": "answer", "id": "1", "decision": "allow", "answers": {}}) + "\n")
                    app.flush()
                    self.assertEqual(out.next(), {"type": "answer_refused", "id": "1", "reason": "expired"})
                    app.close()
                    tab.join(20)
        self.assertEqual((tab.is_alive(), failures), (False, []))


if __name__ == "__main__":
    unittest.main()
