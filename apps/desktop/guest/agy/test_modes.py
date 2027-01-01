"""Checks what the relay writes down for the hook of our plugin (modes.py), as it runs.
Run: python3 -I test_modes.py

What Google's agy does with the hook is tried on the test bed (`scripts/agy`, scene `ownplan`).
"""

import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102

SESSION = "5ad8eb8c-b467-482f-afa8-e8f375fbdcdb"


class ModeTest(RelayTest):
    def file(self, chat=None):
        return os.path.join(self.home, ".cache/cm/agy-modes", chat or self.chat)

    def written(self):
        with open(self.file(), encoding="utf-8") as file:
            return json.load(file)

    def setUp(self):
        super().setUp()
        self.record = os.path.join(self.home, ".gemini/antigravity-cli/brain", SESSION, PARTS["RECORD"])
        os.makedirs(os.path.dirname(self.record))

    def say(self, relay, words, **more):
        """The number of the line."""
        blocks = [{"type": "text", "text": words}]
        return relay.ask("session/prompt", sessionId=SESSION, prompt=blocks, record=self.record, **more)

    def goes(self, relay, words, **more):
        self.assertEqual(relay.answer(self.say(relay, words, **more)), {"stopReason": "end_turn"})

    def set_mode(self, relay, mode):
        """What the file said once agy had the line."""
        return relay.do("session/set_mode", sessionId=SESSION, modeId=mode)

    def test_it_is_written_before_agy_has_it(self):
        relay = self.joined()
        for mode in ("plan", "default", "plan"):
            self.assertEqual(self.set_mode(relay, mode), {"session": SESSION, "mode": mode})
        self.assertEqual(os.listdir(os.path.dirname(self.file())), [self.chat])
        self.assertEqual(os.stat(os.path.dirname(self.file())).st_mode & 0o777, 0o700)

    def test_one_that_was_just_named_is_known_and_keeps_its_mode(self):
        relay = self.joined()
        relay.write({"type": "session", "id": SESSION})
        self.assertTrue(self.soon(lambda: os.path.exists(self.file())))
        self.assertEqual(self.written(), {"session": SESSION, "mode": "default"})
        self.set_mode(relay, "plan")
        relay.write({"type": "session", "id": "another"})
        self.assertTrue(self.soon(lambda: self.written() == {"session": "another", "mode": "plan"}))

    def test_words_about_it_change_nothing(self):
        self.looks("echo on")
        relay = self.joined()
        self.set_mode(relay, "plan")
        words = '{"method": "session/set_mode", "params": {"modeId": "default"}}'
        self.goes(relay, words, modeId="default")
        relay.do("echo", params={"method": "session/set_mode", "modeId": "default"})
        self.assertEqual(self.written()["mode"], "plan")

    def test_a_line_said_again_after_a_break_changes_nothing(self):
        relay = self.joined()
        self.set_mode(relay, "plan")
        self.set_mode(relay, "default")
        relay.drop()
        again = self.rejoin(relay)
        again.ask("session/set_mode", number=1, sessionId=SESSION, modeId="plan")
        again.wrote = 2
        again.do("echo", word="on")
        self.assertEqual(self.written()["mode"], "default")

    def looks(self, *commands):
        """What says how the plugin stands, one command for each look; the last goes on. Each look
        leaves the folder it was asked about."""
        self.looked = os.path.join(self.folder, "looked")
        program = os.path.join(self.folder, "agy-plugin")
        cases = "".join(f"{number}) {command} ;;\n" for number, command in enumerate(commands[:-1], 1))
        with open(program, "w", encoding="utf-8") as file:
            file.write(f'#!/bin/sh\n[ "$1" = look ] || exit 64\necho "$2" >> "{self.looked}"\n'
                       f'case $(wc -l < "{self.looked}") in\n{cases}*) {commands[-1]} ;;\nesac\n')
        os.chmod(program, 0o755)
        self.source = changed(self.source, PLUGIN_PROGRAM=program, LOOK_LIMIT_S=1)

    def looks_made(self):
        if not os.path.exists(self.looked):
            return []
        with open(self.looked, encoding="utf-8") as file:
            return file.read().split()

    def refused(self, relay, number):
        """The error of that number, which no program said."""

        def find():
            read = (json.loads(line) for line in relay.lines.values() if b'"error"' in line)
            return [one["error"] for one in read if one.get("id") == number]

        return relay.until(find)[0]

    def test_a_message_of_one_that_plans_goes_only_while_the_hook_is_there(self):
        self.looks("echo on", "echo off", "echo hidden", "echo missing", "echo on; exit", "echo", "exit 3", "sleep 5", "echo on")
        relay = self.joined()
        self.goes(relay, "a")
        self.assertEqual(self.looks_made(), [])
        self.set_mode(relay, "plan")
        # What says nothing it knows may be on all the same, as one that takes too long.
        for word, code in (("b", None), ("c", -32099), ("d", -32099), ("e", -32099), ("f", None), ("g", -32098),
                           ("h", -32098), ("i", -32098), ("j", None)):
            if code is None:
                self.goes(relay, word)
            else:
                error = self.refused(relay, self.say(relay, word))
                self.assertEqual(error["code"], code, word)
        self.assertEqual(self.looks_made(), [self.work] * 9)
        # Nothing but a message is looked at, and nothing outside plan mode.
        relay.do("session/cancel", words="session/prompt")
        self.set_mode(relay, "default")
        self.goes(relay, "k")
        self.assertEqual(len(self.looks_made()), 9)

    def test_the_app_hears_whether_the_plugin_is_on_again(self):
        self.looks("echo off", "echo", "echo on")
        relay = self.joined()
        for found in (False, None, True):
            self.assertEqual(relay.do("_claude-manager/look"), {"isOn": found})
        self.assertEqual(self.looks_made(), [self.work] * 3)
        # Words of the person's that name it are a message like any other.
        self.goes(relay, "_claude-manager/look")
        self.set_mode(relay, "plan")
        self.goes(relay, "_claude-manager/look")
        self.assertEqual(len(self.looks_made()), 4)

    def test_one_that_was_refused_hides_nothing_said_elsewhere(self):
        """Agy never had it: it answers it no more than it writes it down."""
        for words, calls in (("go", False), ("go on", True)):
            with self.subTest(words):
                self.looks("echo on", "echo off", "echo on")
                relay = self.joined()
                relay.write({"type": "session", "id": SESSION})
                self.set_mode(relay, "plan")
                self.goes(relay, "begin")
                if calls:
                    self.writes("", type="PLANNER_RESPONSE", tool_calls=[{}])
                self.refused(relay, self.say(relay, "go"))
                # In a terminal that is closed again.
                self.writes(f"<USER_REQUEST>\n{words}\n</USER_REQUEST>\n<MORE>", type="USER_INPUT")
                self.say(relay, "lost")
                relay.until(lambda: any(one["type"] == "stale" for one in relay.told))  # noqa: B023
                self.assertEqual(len(self.looks_made()), 2)
                os.remove(self.record)
                os.remove(self.looked)

    def writes(self, words, **row):
        """As agy keeps its record of the conversation."""
        with open(self.record, "a", encoding="utf-8") as file:
            file.write(json.dumps({"created_at": "2099-01-01T00:00:00Z", "content": words, **row}) + "\n")

    def test_without_the_program_that_looks_no_plan_goes_on(self):
        self.source = changed(self.source, PLUGIN_PROGRAM=os.path.join(self.folder, "none"))
        relay = self.joined()
        self.set_mode(relay, "plan")
        self.assertEqual(self.refused(relay, self.say(relay, "a"))["code"], -32099)

    def test_the_refusal_comes_again_to_who_did_not_read_it(self):
        self.looks("echo off")
        relay = self.joined()
        self.set_mode(relay, "plan")
        relay.is_acknowledged = False
        number = self.say(relay, "a")
        self.refused(relay, number)
        read = max(relay.lines) - 1
        relay.drop()
        again = self.rejoin(relay, read=read)
        self.assertEqual(self.refused(again, number)["code"], -32099)
        self.assertEqual(len(self.looks_made()), 1)

    def test_one_turned_back_while_much_is_unread_stops_nothing(self):
        """Who turns it back is also who hears that the app has read."""
        self.looks("echo off")
        relay = self.run_relay(changed(self.source, MAX_KEPT_BYTES=1024 * 1024))
        relay.wait_type("joined")
        self.set_mode(relay, "plan")
        relay.is_acknowledged = False
        many = relay.ask("many", count=300, size=16 * 1024)
        relay.until(lambda: len(relay.lines) > 40)
        time.sleep(0.5)
        self.assertLess(len(relay.lines), 300)
        number = relay.ask("session/prompt", words="a")
        relay.is_acknowledged = True
        relay.write({"type": "read", "n": max(relay.lines)})
        self.assertEqual(self.refused(relay, number)["code"], -32099)
        relay.answer(many)
        self.assertEqual(relay.do("echo", word="on"), {"word": "on"})

    def test_it_goes_with_the_keeper(self):
        relay = self.joined()
        self.set_mode(relay, "plan")
        relay.write({"type": "end"})
        relay.end()
        self.assertFalse(os.path.exists(self.file()))

    def test_what_a_killed_one_left_is_not_believed(self):
        first = self.joined()
        self.set_mode(first, "plan")
        os.kill(self.keeper_of(), signal.SIGKILL)
        first.wait_type("gone")
        left = self.file()
        self.assertTrue(os.path.exists(left))
        self.chat = self.chat.replace("0", "b", 1)
        self.joined()
        self.assertFalse(os.path.exists(left))

    def test_where_it_cannot_be_written_the_one_before_is_gone(self):
        relay = self.joined()
        self.set_mode(relay, "default")
        # Nothing can be put in the place of what is to become the next one.
        os.mkdir(self.file() + ".new")
        self.assertEqual(self.set_mode(relay, "plan"), {})
        self.assertFalse(os.path.exists(self.file()))
        os.rmdir(self.file() + ".new")
        self.assertEqual(self.set_mode(relay, "plan")["mode"], "plan")


if __name__ == "__main__":
    unittest.main()
