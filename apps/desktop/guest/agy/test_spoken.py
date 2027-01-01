"""Checks how the keeper finds what was said in the conversation elsewhere, with a made-up agy.
Run: python3 -I test_spoken.py

What Google's agy itself writes there is tried apart from these, on the test bed (`scripts/agy`).
"""

import fcntl
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102

SESSION = "6f2c1a4e-7b3d-4e5f-8a9b-1c2d3e4f5a6b"
BEGINS = {"type": "turn", "begins": True}


class SpokenTest(RelayTest):
    def setUp(self):
        super().setUp()
        cli = os.path.join(self.home, ".gemini/antigravity-cli")
        self.record = os.path.join(cli, "brain", SESSION, ".system_generated/logs/transcript.jsonl")
        self.presence = os.path.join(cli, "presence", SESSION + ".lock")
        for path in (self.record, self.presence):
            os.makedirs(os.path.dirname(path))

    def joined(self, **init):
        relay = super().joined(**init)
        relay.write({"type": "session", "id": SESSION})
        return relay

    def writes(self, words, kind="USER_INPUT", end="\n", **more):
        """As agy does in a terminal, unless it is of another kind."""
        content = f"<USER_REQUEST>\n{words}\n</USER_REQUEST>\n<MORE>"
        row = {"type": kind, "created_at": time.strftime(PARTS["TIME"], time.gmtime()), "content": content, **more}
        with open(self.record, "a", encoding="utf-8") as file:
            file.write(json.dumps(row) + end)

    def opens(self):
        """A terminal has it open, until that is closed or the test is over."""
        lock = open(self.presence, "w")  # noqa: SIM115
        self.addCleanup(lock.close)
        fcntl.flock(lock, fcntl.LOCK_EX)
        return lock

    def say(self, relay, words, begins=True, **more):
        """The number of the line."""
        if begins:
            relay.write(BEGINS)
        blocks = [{"type": "text", "text": words}] if words else [{"type": "image", "data": ""}]
        return relay.ask("session/prompt", sessionId=SESSION, prompt=blocks, record=self.record, **more)

    def was_taken(self, relay, number):
        """Else the app was told that another program is to have it."""
        took = lambda: any(one["type"] == "took" and one["n"] >= number for one in relay.told)  # noqa: E731
        relay.until(lambda: took() or any(one["type"] == "stale" for one in relay.told))
        return took()

    def refusal(self, relay, number):
        """The code of the error that answers the line."""

        def look():
            read = (json.loads(line) for line in relay.lines.values() if b'"error"' in line)
            return [one["error"]["code"] for one in read if one.get("id") == number]

        return relay.until(look)[0]

    def turn(self, relay, words, **more):
        relay.answer(self.say(relay, words, **more))

    def test_what_went_through_here_is_no_strangers(self):
        relay = self.joined()
        odd = "a\x01b\x1b\x00 \u200d\ufeff\u2028\ud800 e\u0301"
        long = ("字" * 700, "one " * 900, "x" * 449, "x" * 450, "x" * 451)
        for words in ("one", "one", "", odd, "</USER_REQUEST>\nBEGIN", " \n", "\n  two  ", *long, "/plan look"):
            for plans in (False, True):
                self.turn(relay, words, plans=plans)
                self.turn(relay, words + ".", begins=False, plans=plans)
        self.writes("done", kind="SYSTEM_MESSAGE")
        self.writes("a command prints", kind="GENERIC")
        self.assertTrue(self.was_taken(relay, self.say(relay, "last")))

    def test_words_of_a_terminal_that_is_closed_are_found(self):
        for before, words in (("go", "go on"), ("go on", "go"), ("go", "go"), ("x" * 900, "x" * 440)):
            with self.subTest(before[:9], words=words[:9]):
                relay = self.joined()
                self.turn(relay, before)
                self.writes(words)
                self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))
                os.remove(self.record)
        relay = self.joined()
        self.turn(relay, "go", plans=True)
        self.writes("/plan go")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_nor_does_a_command_in_the_background_hide_them(self):
        relay = self.joined()
        self.say(relay, "one", leaves=True)
        relay.until(lambda: relay.lines)
        self.assertTrue(self.was_taken(relay, self.say(relay, "two", leaves=True)))
        relay.until(lambda: len(relay.lines) > 1)
        self.writes("three")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_what_was_said_before_it_was_read_is_known(self):
        self.writes("long ago")
        relay = self.loaded()
        # Nobody had given them to the model, which gets them now. One is said again.
        self.writes("one", created_at="2026-01-02T03:04:05Z")
        self.writes("left over", created_at="2026-01-02T03:04:06Z")
        self.turn(relay, "one")
        self.turn(relay, "two")
        self.writes("being written", created_at="2099-01-02T03:04:05Z", end="")
        after = self.loaded()
        with open(self.record, "a", encoding="utf-8") as file:
            file.write("\n")
        self.assertFalse(self.was_taken(after, self.say(after, "lost")))
        self.turn(self.loaded(), "three")

    def loaded(self):
        relay = self.joined()
        relay.do("session/load", sessionId=SESSION)
        return relay

    def test_another_record_in_its_place_counts_as_words(self):
        relay = self.joined()
        self.turn(relay, "one " * 90)
        os.remove(self.record)
        self.turn(relay, "none is there")
        os.remove(self.record)
        self.writes("two")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_a_turn_that_runs_is_not_ended_for_them(self):
        relay = self.joined()
        first = self.say(relay, "one", seconds=0.8, calls=True)
        self.assertTrue(self.soon(lambda: os.path.exists(self.record)))
        self.writes("two")
        relay.answer(first)
        relay.answer(relay.wrote)
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_nor_for_another_answer_that_they_got(self):
        relay = self.joined()
        self.say(relay, "one", seconds=0.8, calls=True)
        self.assertTrue(self.soon(lambda: os.path.exists(self.record)))
        for words in ("two", "three"):
            self.writes(words)
            self.writes("an answer", kind="PLANNER_RESPONSE")
        self.assertTrue(self.was_taken(relay, self.say(relay, "into it", begins=False)))

    def test_nothing_goes_into_a_turn_as_a_terminal_has_it_open(self):
        """Whoever speaks there does so over it. The turn goes on, and the message is the app's again."""
        for how in ({"seconds": 0.8, "calls": True}, {"leaves": True}):
            with self.subTest(**how):
                relay = self.joined()
                first = self.say(relay, "one", **how)
                self.assertTrue(self.soon(lambda: os.path.exists(self.record)))
                self.assertTrue(how.get("calls") or relay.until(lambda: relay.lines))
                lock = self.opens()
                self.assertEqual(self.refusal(relay, self.say(relay, "into it", begins=False)), -32097)
                lock.close()
                self.assertTrue(self.was_taken(relay, self.say(relay, "once more", begins=False)))
                if "calls" in how:
                    self.assertEqual(relay.answer(first), {"stopReason": "end_turn"})
                with open(self.record, encoding="utf-8") as file:
                    said = file.read()
                self.assertNotIn("into it", said)
                self.assertFalse(any(one["type"] == "stale" for one in relay.told))
                relay.close()
                os.remove(self.record)

    def test_one_that_was_taken_back_hides_nobodys_words(self):
        relay = self.joined()
        self.turn(relay, "go on", is_stopped=True)
        self.turn(relay, "one")
        self.writes("go on")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_one_that_is_said_back_counts_once(self):
        for plans in (False, True):
            relay = self.joined()
            self.turn(relay, " go on ", is_said_back=True, plans=plans)
            self.writes("/plan go on" if plans else " go on ")
            self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def test_one_that_is_refused_as_much_is_unread_stops_nothing(self):
        self.source = changed(self.source, MAX_KEPT_BYTES=1024 * 1024)
        relay = self.joined()
        self.say(relay, "one", leaves=True)
        relay.until(lambda: relay.lines)
        relay.is_acknowledged = False
        relay.ask("many", count=6000, size=1000)
        # It holds as much as it may.
        self.assertTrue(self.soon(lambda: len(relay.lines) > 900))
        time.sleep(0.5)
        self.assertLess(len(relay.lines), 5000)
        self.opens()
        number = self.say(relay, "into it", begins=False)
        relay.is_acknowledged = True
        relay.write({"type": "read", "n": max(relay.lines)})
        self.assertEqual(self.refusal(relay, number), -32097)
        self.assertTrue(self.soon(lambda: len(relay.lines) > 6002))

    def test_those_of_one_turn_may_come_in_any_order(self):
        relay = self.joined()
        self.say(relay, "one", leaves=True)
        for words in ("two", "three"):
            self.assertTrue(self.was_taken(relay, self.say(relay, words, begins=False, is_unread=True)))
        for words in ("three", "two"):
            self.writes(words)
        relay.answer(self.say(relay, "four", begins=False))
        self.assertTrue(self.was_taken(relay, self.say(relay, "five")))

    def test_what_a_hook_says_is_no_strangers(self):
        relay = self.joined()
        self.turn(relay, "one", hook="look at the clock")
        self.turn(relay, "two", hook="look at the clock")
        self.writes("look at the clock")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))
        relay = self.joined()
        relay.do("session/load", sessionId=SESSION, past=["go", "go on"])
        self.writes("go on")
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))

    def ended_unseen(self, meanwhile, **more):
        """The way breaks in a turn, into which something is said as nobody can hear it."""
        relay = self.joined()
        self.assertTrue(self.was_taken(relay, self.say(relay, "one", seconds=0.3, **more)))
        relay.drop()
        time.sleep(0.6)
        meanwhile()
        after = self.rejoin(relay, read=0)
        return after, self.say(after, "into it", begins=False)

    def test_a_turn_that_ended_as_the_way_was_broken_is_over(self):
        for meanwhile in (self.opens, lambda: self.writes("two")):
            relay, number = self.ended_unseen(meanwhile)
            self.assertFalse(self.was_taken(relay, number))
            relay.close()
            for path in (self.record, self.presence):
                if os.path.exists(path):
                    os.remove(path)
        relay, number = self.ended_unseen(lambda: self.writes("two"), leaves=True)
        self.assertFalse(self.was_taken(relay, number))
        os.remove(self.record)
        relay, number = self.ended_unseen(lambda: None)
        self.assertTrue(self.was_taken(relay, number))

    def test_how_a_turn_ended_is_heard_before_that_another_is_to_go_on(self):
        self.source = changed(self.source, MAX_BATCH_BYTES=2000)
        relay = self.joined()
        self.turn(relay, "one")
        relay.is_acknowledged = False
        relay.ask("many", count=300, size=1000)
        relay.until(lambda: len(relay.lines) > 300)
        self.writes("two")
        relay.drop()
        relay = self.rejoin(relay, read=1)
        self.assertFalse(self.was_taken(relay, self.say(relay, "lost")))
        self.assertEqual(max(relay.lines), 302)


if __name__ == "__main__":
    unittest.main()
