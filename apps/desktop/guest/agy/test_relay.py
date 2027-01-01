"""Checks the relay as it runs: its program on its input, and a made-up agy.
Run: python3 -I test_relay.py

What Google's agy itself does with it is tried apart from these, on the test bed (`scripts/agy`).
"""

import contextlib
import ctypes
import fcntl
import os
import sqlite3
import types
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
for name in ("assemble.py", "running.py"):
    with open(os.path.join(HERE, name), encoding="utf-8") as source:
        exec(compile(source.read(), name, "exec"))  # noqa: S102

MIB = 1024 * 1024


class PassingOnTest(RelayTest):
    def test_the_programs_lines_come_numbered_from_one(self):
        relay = self.joined()
        joined = relay.wait_type("joined")
        self.assertEqual((joined["took"], joined["protocol"]), (0, 1))
        self.assertEqual(relay.do("echo", word="hi"), {"word": "hi"})
        relay.do("many", count=3, size=10)
        self.assertEqual(sorted(relay.lines), [1, 2, 3, 4, 5])
        self.assertEqual([one["n"] for one in relay.told if one["type"] == "took"], [1, 2])

    def test_a_long_line_comes_whole_in_pieces_the_app_keeps(self):
        relay = self.joined()
        words = "word • " * (MIB // 2)
        self.assertEqual(relay.do("echo", words=words)["words"], words)
        self.assertLessEqual(relay.longest, MIB)

    def test_bytes_that_are_no_text_come_as_they_are(self):
        relay = self.joined()
        said = b'{"text":"a\xff\xfe b\\u0000"}'
        relay.ask("raw", **raw(said + b"\nnot json\n\n"))
        self.assertEqual(relay.until(lambda: len(relay.lines) >= 4) and relay.lines[1], said)
        self.assertEqual((relay.lines[2], relay.lines[3]), (b"not json", b""))
        self.assertEqual(relay.do("echo", still=1), {"still": 1})

    def test_a_line_nobody_can_hold_is_told_of(self):
        relay = self.run_relay(changed(self.source, MAX_AGY_LINE=1000))
        relay.wait_type("joined")
        relay.ask("many", count=1, size=5000)
        dropped = relay.wait_type("dropped")
        self.assertEqual(dropped["n"], 1)
        self.assertGreater(dropped["bytes"], 5000)
        self.assertEqual(relay.do("echo", still=1), {"still": 1})
        self.assertNotIn(1, relay.lines)

    def test_a_line_that_cannot_be_looked_through_costs_only_itself(self):
        def hide(_line):
            raise ZeroDivisionError

        keeper = types.SimpleNamespace(masks=types.SimpleNamespace(hide=hide))
        said = PARTS["Keeper"].shaped(keeper, b"line\n", 5, 7)
        self.assertEqual(json.loads(said), {"type": "dropped", "n": 7, "bytes": 5})

    def test_a_line_cut_off_as_the_program_ended_is_told_of(self):
        relay = self.joined()
        relay.ask("die", code=3, half='{"cut off')
        relay.wait_type("exited")
        told = [one for one in relay.told if one["type"] in ("dropped", "exited")]
        self.assertEqual(told[0]["type"], "dropped")
        self.assertEqual(told[1], {"type": "exited", "code": 3, "said": None})

    def test_the_program_works_in_the_folder_and_is_known_by_its_mark(self):
        environment = self.joined().do("env", names=["CM_AGY_CHAT", "HOME"])
        self.assertEqual(environment, {"CM_AGY_CHAT": self.chat, "HOME": self.home, "cwd": self.work})

    def test_the_app_asks_for_files_beside_the_conversation(self):
        with open(os.path.join(self.work, "readme.md"), "w", encoding="utf-8"):
            pass
        relay = self.joined()
        relay.write({"type": "list_files", "requestId": "r1", "query": "read", "limit": 5})
        answer = relay.until(lambda: [one for one in relay.told if one.get("requestId") == "r1"])[0]
        self.assertIn("readme.md", json.dumps(answer))

    def test_an_odd_word_of_the_apps_ends_nothing(self):
        relay = self.joined()
        relay.write({"type": "read"})
        relay.write_raw(b"{ no json\n")
        self.assertEqual(relay.wait_type("trouble"), {"type": "trouble", "kind": "KeyError"})
        self.assertEqual(relay.do("echo", still=1), {"still": 1})


class KeyTest(RelayTest):
    KEY = "bed-not-a-key-at-all"

    def keep(self, key):
        with open(self.key_file, "w", encoding="utf-8") as file:
            file.write(f"key={key}\nbase=https://example.com\n")

    def test_the_key_is_in_nothing_the_app_hears(self):
        self.keep(self.KEY)
        relay = self.joined()
        self.assertEqual(relay.do("echo", said=f"KEY={self.KEY}!"), {"said": "KEY=•••!"})
        # agy tells it again when the conversation is opened, and the app knows it by that.
        update = {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": self.KEY}}
        line = json.dumps({"method": "session/update", "params": {"update": update}}).encode()
        relay.ask("raw", **raw(line + b"\n"))
        self.assertEqual(relay.until(lambda: line in relay.lines.values()), True)

    def test_one_that_is_no_longer_kept_is_not_told_with_the_past(self):
        googles = f"FIRST=AIza{'0aB_' * 9}\nSECOND=AQ.{'0aB_' * 9}\n"
        told = {"name": "env", "content": f"HOME=/\nGEMINI_API_KEY={self.KEY}\n{googles}"}
        hidden = {"name": "env", "content": "HOME=/\nGEMINI_API_KEY=•••\nFIRST=•••\nSECOND=•••\n"}
        self.assertEqual(self.joined().do("echo", **told), hidden)
        self.keep("another-key-by-now")
        self.assertEqual(self.joined().do("echo", **told), hidden)

    def test_only_words_are_changed_and_a_line_stays_what_it_was(self):
        masks = PARTS["Masks"](self.key_file)

        def said(message, key="12345678"):
            self.keep(key)
            masks.looked_at = None
            return json.loads(masks.hide(json.dumps(message).encode()))

        ids = {"id": 7, "result": {"size": 912345678, "sessionId": "12345678-aaaa"}}
        self.assertEqual(said({**ids, "text": "it is 12345678"}), {**ids, "text": "it is •••"})
        self.assertEqual(said(ids, key="sessionId"), ids)
        listed = {"method": "log", "params": ["GEMINI_API_KEY=short", '{"GEMINI_API_KEY": "short"}']}
        shown = {"method": "log", "params": ["GEMINI_API_KEY=•••", '{"GEMINI_API_KEY": "•••"}']}
        self.assertEqual(said(listed), shown)
        # A picture may hold such letters, and nothing is hidden behind the key's name.
        for words in ("x" * 9 + "AIza" + "0" * 60, "GEMINI_API_KEY=$(it) x", "GEMINI_API_KEY=;{it,x}|sh"):
            self.assertEqual(said({"data": words}), {"data": words})
        printed = {"text": "  GEMINI_API_KEY: 'us:er!$1',\n  B: 'b'"}
        self.assertEqual(said(printed), {"text": "  GEMINI_API_KEY: '•••',\n  B: 'b'"})
        self.assertEqual(said({"c": "GEMINI_API_KEY=a;{it,x}|sh"}), {"c": "GEMINI_API_KEY=•••;{it,x}|sh"})

    def test_a_line_too_deep_to_look_through_is_hidden_all_the_same(self):
        self.keep(self.KEY)
        line = b'{"params":' + b"[" * 5000 + b'"' + self.KEY.encode() + b'"' + b"]" * 5000 + b"}"
        said = PARTS["Masks"](self.key_file).hide(line)
        self.assertNotIn(self.KEY.encode(), said)

    def test_a_program_that_cannot_start_does_not_tell_it_either(self):
        self.keep(self.KEY)
        self.environment |= {"FAKE_AGY_SAYS": f"first\nno good: {self.KEY}\n", "FAKE_AGY_ENDS": "78"}
        relay = self.joined()
        self.assertEqual(relay.wait_type("exited"), {"type": "exited", "code": 78, "said": "no good: •••"})


class BesideTest(RelayTest):
    """Somebody's own agy in the same conversation."""

    def setUp(self):
        super().setUp()
        self.source = changed(self.source, SETTLE_S=0.2)
        self.session = "6f2c1a4e-7b3d-4e5f-8a9b-1c2d3e4f5a6b"
        folder = os.path.join(self.home, ".gemini/antigravity-cli/conversations")
        os.makedirs(folder)
        self.path = os.path.join(folder, self.session + ".db")
        self.agys = self.opened()
        self.agys.execute("PRAGMA journal_mode = wal")
        self.agys.execute("CREATE TABLE steps (words)")
        self.write("one" * 5000)
        self.relay = self.joined()
        self.relay.write({"type": "session", "id": self.session})

    def opened(self):
        connection = sqlite3.connect(self.path, isolation_level=None)
        self.addCleanup(connection.close)
        return connection

    def write(self, words, by=None):
        (by or self.agys).execute("INSERT INTO steps VALUES (?)", (words,))

    def stands_still(self):
        self.relay.write({"type": "still"})
        time.sleep(0.6)

    def strange(self):
        return [one for one in self.relay.told if one["type"] in ("stale", "trouble")]

    def test_nothing_is_given_to_one_that_does_not_know_what_was_said(self):
        self.relay.do("echo", word="one")
        self.stands_still()
        self.write("two", self.opened())
        number = self.relay.ask("echo", word="lost")
        self.assertEqual(self.relay.wait_type("stale"), {"type": "stale"})
        self.relay.ask("echo", word="lost too")
        time.sleep(0.3)
        self.assertEqual(max(one["n"] for one in self.relay.told if one["type"] == "took"), number - 1)
        self.assertEqual(self.strange(), [{"type": "stale"}])
        # Said again to one that comes back.
        self.relay.drop()
        after = self.rejoin(self.relay)
        self.assertEqual(after.wait_type("stale"), {"type": "stale"})
        # Its end is heard behind all that is not taken.
        after.ask("echo", word="lost as well")
        after.write({"type": "end"})
        self.assertEqual(after.wait_type("exited")["code"], 0)

    def test_what_agy_writes_itself_is_no_strangers(self):
        self.stands_still()
        self.assertEqual(self.relay.do("echo", word="one"), {"word": "one"})
        # In a turn, however long it says nothing.
        time.sleep(0.4)
        self.write("two")
        self.assertEqual(self.relay.do("echo", word="two"), {"word": "two"})
        self.stands_still()
        # As it closes the file after a while.
        self.agys.close()
        self.assertFalse(os.path.exists(self.path + "-wal"))
        self.assertEqual(self.relay.do("echo", word="three"), {"word": "three"})
        self.assertEqual(self.strange(), [])

    def test_it_is_told_by_what_the_file_holds(self):
        with mock.patch.dict(PARTS, CONVERSATIONS=os.path.dirname(self.path)):
            now = PARTS["Written"](self.session)
            for quiet in ("PRAGMA wal_checkpoint(PASSIVE)", "SELECT * FROM steps", "PRAGMA wal_checkpoint(TRUNCATE)"):
                self.agys.execute(quiet).fetchall()
                self.assertTrue(now.is_as_it_was(), quiet)
            other = self.opened()
            other.execute("PRAGMA cache_size = 2")
            other.execute("BEGIN")
            for _ in range(200):
                self.write("three" * 500, other)
            self.assertGreater(os.path.getsize(self.path + "-wal"), 200_000)
            self.assertTrue(now.is_as_it_was(), "it is not done with that")
            # Nor is one that broke off in it.
            other.execute("ROLLBACK")
            self.assertTrue(now.is_as_it_was())
            other.execute("BEGIN")
            self.write("three", other)
            other.execute("COMMIT")
            self.assertFalse(now.is_as_it_was())
            for words in ("UPDATE steps SET words = 'two' WHERE rowid = 1", "DELETE FROM steps", "VACUUM"):
                self.assertTrue(now.is_as_it_was())
                other.execute(words)
                self.assertFalse(now.is_as_it_was(), words)
            # The log begins anew, before what is left of the last.
            self.agys.execute("PRAGMA wal_checkpoint(RESTART)").fetchall()
            self.assertTrue(now.is_as_it_was())
            self.write("four")
            self.assertFalse(now.is_as_it_was())
            other.close()
            self.agys.close()
            self.assertTrue(now.is_as_it_was())
            os.remove(self.path)
            self.assertFalse(now.is_as_it_was())

    def test_where_nobody_can_tell_it_counts_as_written(self):
        with mock.patch.dict(PARTS, CONVERSATIONS=os.path.dirname(self.path)):
            now, held_by = PARTS["Written"](self.session), PARTS["held_by"]
            # What was written this moment is read once more.
            self.assertTrue(self.soon(lambda: now.is_as_it_was() and now.stamps))
            with mock.patch.dict(PARTS, held_by=mock.Mock(side_effect=PermissionError)):
                self.assertTrue(now.is_as_it_was(), "nobody touched it")
                self.write("two")
                self.assertFalse(now.is_as_it_was())
                self.write("three")
                self.assertFalse(now.is_as_it_was(), "nor is one unread like another")
            self.assertFalse(now.is_as_it_was(), "it is read again")
            self.assertTrue(now.is_as_it_was())
            # A write that takes part of itself back leaves frames that hide those behind them.
            path = os.path.join(self.folder, "small.db")
            small = sqlite3.connect(path, isolation_level=None)
            self.addCleanup(small.close)
            for words in ("page_size = 512", "auto_vacuum = 1", "journal_mode = wal", "cache_size = 3"):
                small.execute(f"PRAGMA {words}")
            small.execute("CREATE TABLE steps (words)")
            seen = {held_by(path)}
            for words in ("BEGIN", *["one"] * 20, "SAVEPOINT s", *["two"] * 40, "ROLLBACK TO s", "COMMIT", "four"):
                sql = words if words.isupper() or " s" in words else "INSERT INTO steps VALUES (randomblob(3000))"
                small.execute(sql)
            with self.assertRaises(ValueError):
                seen.add(held_by(path))

    def test_a_write_is_not_forgotten_as_agy_says_something(self):
        self.relay.ask("sleep", seconds=1.2)
        self.stands_still()
        self.write("two", self.opened())
        time.sleep(1.2)
        self.relay.ask("echo", word="lost")
        self.assertEqual(self.relay.wait_type("stale"), {"type": "stale"})

    def in_terminal(self):
        """Locks the conversation as agy does in a terminal, until the test is over."""
        folder = os.path.join(self.home, ".gemini/antigravity-cli/presence")
        os.makedirs(folder, exist_ok=True)
        lock = open(os.path.join(folder, self.session + ".lock"), "w")  # noqa: SIM115
        self.addCleanup(lock.close)
        fcntl.flock(lock, fcntl.LOCK_EX)
        return lock

    def test_no_turn_begins_while_a_terminal_has_the_conversation(self):
        turn = {"type": "turn", "begins": True}
        self.relay.write(turn)
        self.relay.do("echo", word="one")
        self.stands_still()
        lock = self.in_terminal()
        # One that runs is told all it needs.
        self.relay.write({"type": "turn", "begins": False})
        self.assertEqual(self.relay.do("echo", word="two"), {"word": "two"})
        fcntl.flock(lock, fcntl.LOCK_UN)
        self.relay.write(turn)
        self.assertEqual(self.relay.do("echo", word="three"), {"word": "three"})
        fcntl.flock(lock, fcntl.LOCK_EX)
        self.relay.write(turn)
        number = self.relay.ask("echo", word="lost")
        self.assertEqual(self.relay.wait_type("stale"), {"type": "stale"})
        self.assertEqual(max(one["n"] for one in self.relay.told if one["type"] == "took"), number - 1)

    def test_what_was_said_as_the_way_broke_is_not_given_over_a_terminals_words(self):
        self.relay.do("echo", word="one")
        self.relay.drop()
        self.in_terminal()
        relay = self.rejoin(self.relay)
        relay.wait_type("joined")
        # The app says it over this way too, before the line that it gives again.
        relay.write({"type": "turn", "begins": True})
        number = relay.ask("echo", word="lost")
        self.assertEqual(relay.wait_type("stale"), {"type": "stale"})
        self.assertNotIn({"type": "took", "n": number}, relay.told)

    def test_a_lock_of_its_own_is_no_terminal(self):
        lock, own = self.in_terminal(), {os.getpid()}
        with mock.patch.dict(PARTS, PRESENCE=os.path.dirname(lock.name)):
            look = PARTS["is_in_terminal"]
            self.assertTrue(look(self.session, lambda pid: False))
            self.assertFalse(look(self.session, own.__contains__))
            with mock.patch.dict(PARTS, lockers=mock.Mock(return_value=set())):
                self.assertTrue(look(self.session, own.__contains__), "nobody can tell whose it is")
            with mock.patch.dict(PARTS, lockers=mock.Mock(side_effect=PermissionError)):
                self.assertTrue(look(self.session, own.__contains__))
            fcntl.flock(lock, fcntl.LOCK_UN)
            self.assertFalse(look(self.session, lambda pid: False))
            for session in (None, "../../settings", "nobody-said-that"):
                self.assertFalse(look(session, lambda pid: False))

    def test_a_write_in_the_same_tick_is_seen(self):
        with mock.patch.dict(PARTS, CONVERSATIONS=os.path.dirname(self.path)):
            os.utime(self.path + "-wal")
            now, state = PARTS["Written"](self.session), os.stat(self.path + "-wal")
            with open(self.path + "-wal", "r+b") as log:
                log.write(bytes(state.st_size))
            os.utime(self.path + "-wal", ns=(state.st_atime_ns, state.st_mtime_ns))
            self.assertFalse(now.is_as_it_was())

    def test_one_that_cannot_be_named_is_nobodys(self):
        for session in (None, "../../settings", 7):
            now = PARTS["Written"](session)
            self.assertEqual((now.path, now.is_as_it_was()), (None, True))

    def test_the_file_is_looked_at_once_agy_is_through_with_it(self):
        keeper = types.SimpleNamespace(changed=threading.Lock(), moves=2, left_as=None, init={})
        PARTS["Keeper"].look_at_file(keeper, 1)
        self.assertIsNone(keeper.left_as, "something was said since")
        PARTS["Keeper"].look_at_file(keeper, 2)
        self.assertIsNotNone(keeper.left_as)


class BreakTest(RelayTest):
    def test_the_program_goes_on_and_the_next_line_is_the_one_after_the_last(self):
        relay = self.joined()
        relay.do("echo", word="one")
        relay.ask("many", count=2000, size=100)
        relay.until(lambda: len(relay.lines) > 5)
        relay.drop()
        last = max(relay.lines)
        after = self.rejoin(relay)
        after.until(lambda: 2002 in after.lines)
        self.assertEqual(sorted(after.lines), list(range(last + 1, 2003)))
        said = [json.loads({**relay.lines, **after.lines}[number])["index"] for number in range(2, 2002)]
        self.assertEqual(said, list(range(2000)))
        self.assertEqual(after.do("echo", word="two"), {"word": "two"})

    def test_what_the_app_did_not_say_it_has_comes_again(self):
        relay = self.run_relay()
        relay.is_acknowledged = False
        relay.run = relay.wait_type("joined")["run"]
        relay.do("many", count=5, size=10)
        relay.write({"type": "read", "n": 2})
        relay.do("echo", word="sent")
        relay.drop()
        after = self.rejoin(relay, read=4)
        after.until(lambda: 7 in after.lines)
        self.assertEqual(sorted(after.lines), [5, 6, 7])

    def test_a_line_cut_off_by_the_break_was_never_said(self):
        relay = self.joined()
        relay.do("echo", word="one")
        whole = json.dumps({"id": 2, "method": "echo", "params": {"word": "two"}}).encode()
        relay.write_raw(b"2 " + whole[:20])
        time.sleep(0.2)
        relay.drop()
        after = self.rejoin(relay)
        self.assertEqual(after.wait_type("joined")["took"], 1)
        self.assertEqual(after.answer(after.ask("echo", number=2, word="two")), {"word": "two"})
        self.assertEqual(sorted(after.lines), [2])

    def test_pieces_cut_off_by_the_break_do_not_mix_with_what_is_said_again(self):
        relay = self.joined()
        relay.write_raw(b'1+ {"id": 1, "method": "ech')
        relay.write_raw(b"\n")
        time.sleep(0.2)
        relay.drop()
        after = self.rejoin(relay)
        after.wrote = 0
        self.assertEqual(after.do("echo", word="whole"), {"word": "whole"})

    def test_a_line_said_twice_is_given_once(self):
        relay = self.joined()
        relay.do("echo", word="one")
        relay.drop()
        after = self.rejoin(relay)
        after.ask("echo", number=1, word="one")
        self.assertEqual(after.answer(after.ask("echo", number=2, word="two")), {"word": "two"})
        self.assertEqual(sorted(after.lines), [2])

    def test_a_gap_is_not_passed_over(self):
        relay = self.joined()
        relay.do("echo", word="one")
        relay.ask("echo", number=3, word="three")
        self.assertEqual(relay.end(), (0, b""))
        after = self.rejoin(relay)
        self.assertEqual(after.wait_type("joined")["took"], 1)

    def test_the_latest_who_comes_is_the_app(self):
        relay = self.joined()
        relay.do("echo", word="one")
        after = self.rejoin(relay)
        after.wait_type("joined")
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(after.do("echo", word="two"), {"word": "two"})

    def test_nobody_comes_in_without_the_word(self):
        relay = self.joined()
        relay.drop()
        relay.run = "0" * 32
        other = self.rejoin(relay)
        self.assertEqual(other.wait_type("gone"), {"type": "gone"})
        self.assertEqual(other.end(), (0, b""))

    def test_how_it_ended_waits_for_the_app(self):
        relay = self.joined()
        relay.ask("sleep", seconds=0.4)
        last = relay.ask("die", code=3)
        relay.until(lambda: {"type": "took", "n": last} in relay.told)
        relay.drop()
        time.sleep(0.8)
        after = self.rejoin(relay)
        self.assertEqual(after.wait_type("exited"), {"type": "exited", "code": 3, "said": None})
        self.assertEqual(json.loads(after.lines[1])["result"], {"seconds": 0.4})
        after.write({"type": "end"})
        self.assertEqual(after.end(), (0, b""))
        self.assertFalse(os.path.exists(self.socket_of(self.chat)))

    def test_one_nobody_comes_back_to_ends(self):
        relay = self.run_relay(changed(self.source, LEASE_S=1))
        relay.wait_type("joined")
        relay.do("commands", seconds=self.seconds)
        self.assertTrue(self.soon(lambda: len(sleeping(self.seconds)) == 4))
        # Not while the app is there.
        time.sleep(1.5)
        self.assertEqual(relay.do("echo", still=1), {"still": 1})
        relay.drop()
        self.assertTrue(self.soon(lambda: not sleeping(self.seconds) and self.keeper_of() is None, 15))


class FullTest(RelayTest):
    COUNT, SIZE = 3000, 10_000

    def test_when_much_is_unread_the_program_waits_and_nothing_is_lost(self):
        relay = self.run_relay(changed(self.source, MAX_KEPT_BYTES=2 * MIB), is_read=False)
        relay.is_acknowledged = False
        relay.ask("many", count=self.COUNT, size=self.SIZE)
        time.sleep(1.5)
        with open(f"/proc/{self.keeper_of()}/status", encoding="ascii") as file:
            memory = next(int(line.split()[1]) for line in file if line.startswith("VmRSS"))
        self.assertLess(memory, 40 * 1024, "of the 30 MB it only holds its share")
        relay.start_reading()
        run = relay.wait_type("joined")["run"]
        relay.until(lambda: relay.lines)
        time.sleep(1)
        # Read, but not said to be: it is held all the same.
        self.assertLess(len(relay.lines), 300)
        relay.drop()
        relay.run, last = run, max(relay.lines)
        after = self.rejoin(relay)
        after.until(lambda: self.COUNT + 1 in after.lines)
        self.assertEqual(sorted(after.lines), list(range(last + 1, self.COUNT + 2)))

    def test_the_end_is_told_after_the_last_line(self):
        source = changed(self.source, MAX_KEPT_BYTES=MIB, READ_WAIT_S=0.2)
        relay = self.run_relay(source, is_read=False)
        relay.is_acknowledged = False
        relay.start_reading()
        # A little more than is held, which the program gets rid of all the same.
        relay.ask("many", count=110, size=self.SIZE)
        relay.ask("die", code=3)
        relay.until(lambda: len(relay.lines) > 90)
        time.sleep(1.5)
        self.assertEqual([one for one in relay.told if one["type"] == "exited"], [])
        relay.is_acknowledged = True
        relay.write({"type": "read", "n": max(relay.lines)})
        self.assertEqual(relay.wait_type("exited")["code"], 3)
        self.assertEqual(len(relay.lines), 111)

    def test_one_who_reads_again_after_a_while_is_still_waited_for(self):
        with mock.patch.dict(PARTS, MAX_KEPT_BYTES=100):
            kept = PARTS["Kept"](threading.Condition())
            add = lambda: kept.add(lambda _: time.sleep(0.05) or b"x" * 60)  # noqa: E731
            add(), add()
            reading = threading.Thread(target=lambda: [add(), add(), add()], daemon=True)
            reading.start()

            def join(_wait):
                if kept.is_full():
                    # Just as the wait is over.
                    kept.has_read(kept.last)
                else:
                    self.soon(lambda: kept.is_full() or not reading.is_alive())

            keeper = types.SimpleNamespace(kept=kept, reading=types.SimpleNamespace(is_alive=reading.is_alive, join=join))
            PARTS["Keeper"].read_out(keeper)
            self.assertEqual((kept.last, reading.is_alive()), (5, False))

    def test_one_who_reads_slowly_gets_all_of_a_long_line(self):
        relay = self.run_relay(changed(self.source, LAST_WORDS_WAIT_S=1), is_read=False)
        size, got = 8 * MIB, b""
        relay.ask("many", count=1, size=size)
        time.sleep(1)
        relay.write({"type": "end"})
        while piece := os.read(relay.process.stdout.fileno(), 128 * 1024):
            got += piece
            time.sleep(0.04)
        self.assertGreater(len(got), size)
        self.assertIn(b'{"type":"exited","code":0,"said":null}\n', got[-200:])

    def test_it_ends_though_nobody_reads(self):
        relay = self.run_relay(changed(self.source, MAX_KEPT_BYTES=MIB), is_read=False)
        relay.ask("commands", seconds=self.seconds)
        relay.ask("many", count=self.COUNT, size=self.SIZE)
        self.assertTrue(self.soon(lambda: len(sleeping(self.seconds)) == 4))
        relay.write({"type": "end"})
        self.assertTrue(self.soon(lambda: not sleeping(self.seconds)))
        # By itself: closing its input is enough, as somebody reads what it says until then.
        relay.start_reading()
        self.assertEqual(relay.wait_type("exited")["code"], 0)
        self.assertTrue(self.soon(lambda: self.keeper_of() is None))


class EndTest(RelayTest):
    def test_the_program_and_all_it_started_end_with_it(self):
        relay = self.joined()
        relay.do("commands", seconds=self.seconds)
        self.assertTrue(self.soon(lambda: len(sleeping(self.seconds)) == 4))
        relay.write({"type": "end"})
        self.assertEqual(relay.wait_type("exited"), {"type": "exited", "code": 0, "said": None})
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(relay.told[-1], {"type": "ended"})
        self.assertEqual(sleeping(self.seconds), [])
        self.assertIsNone(self.keeper_of())

    def test_one_that_does_not_listen_is_killed_within_seconds(self):
        relay = self.joined()
        relay.do("commands", seconds=self.seconds)
        relay.do("deaf")
        began = time.monotonic()
        relay.write({"type": "end"})
        self.assertEqual(relay.wait_type("exited")["code"], -9)
        self.assertEqual(relay.end(), (0, b""))
        self.assertLess(time.monotonic() - began, 9)
        self.assertEqual(sleeping(self.seconds), [])

    def test_its_commands_end_when_it_breaks_off(self):
        relay = self.joined()
        relay.do("commands", seconds=self.seconds)
        relay.ask("die", code=2, said="words nobody should see")
        self.assertEqual(relay.wait_type("exited"), {"type": "exited", "code": 2, "said": None})
        self.assertEqual(sleeping(self.seconds), [])

    def test_why_it_did_not_start(self):
        self.environment |= {"FAKE_AGY_SAYS": "agy is not installed yet\n", "FAKE_AGY_ENDS": "127"}
        exited = self.joined().wait_type("exited")
        self.assertEqual(exited, {"type": "exited", "code": 127, "said": "agy is not installed yet"})

    def test_the_last_relay_leaves_the_next_ones_program_alone(self):
        ended, told = [], []
        parts = {
            "KEEPERS": os.path.join(self.folder, "k"),
            "greeted": lambda *_: True,
            "pass_on": lambda *_: True,
            "end_all": ended.append,
            "say": told.append,
        }
        # Nobody was there; by its turn the next one has begun.
        with mock.patch.dict(PARTS, parts), mock.patch.object(PARTS["Place"], "is_kept", side_effect=[False, True]):
            PARTS["converse"]({"chat": self.chat, "wants": "join", "run": "x", "read": 0})
        self.assertEqual((ended, told), ([], [{"type": "gone"}]))

    def test_nothing_is_left_when_the_keeper_is_killed(self):
        relay = self.joined()
        relay.do("commands", seconds=self.seconds)
        os.kill(self.keeper_of(), signal.SIGKILL)
        self.assertEqual(relay.wait_type("gone"), {"type": "gone"})
        self.assertEqual(relay.end(), (0, b""))
        self.assertEqual(sleeping(self.seconds), [])

    def test_the_next_one_ends_what_both_left(self):
        relay = self.joined()
        relay.do("commands", seconds=self.seconds)
        relay.process.kill()
        os.kill(self.keeper_of(), signal.SIGKILL)
        time.sleep(0.2)
        self.assertTrue(self.soon(lambda: len(sleeping(self.seconds)) == 4))
        self.chat = self.chat.replace("0", "a", 1)
        self.joined()
        self.assertEqual(sleeping(self.seconds), [])

    def test_whoever_begins_anew_ends_the_one_before(self):
        first = self.joined()
        first.do("commands", seconds=self.seconds)
        keeper = self.keeper_of()
        second = self.joined()
        self.assertEqual(sleeping(self.seconds), [])
        self.assertNotEqual(self.keeper_of(), keeper)
        self.assertEqual(second.do("echo", word="new"), {"word": "new"})
        self.assertEqual(sorted(second.lines), [1])

    def test_a_conversation_is_only_ever_open_once(self):
        first, first_chat = self.joined(), self.chat
        first.do("commands", seconds=self.seconds)
        first.write({"type": "session", "id": "s-1"})
        first.do("echo", word="told")
        self.chat = first_chat.replace("0", "b", 1)
        self.joined(session="s-2")
        self.assertTrue(self.soon(lambda: len(sleeping(self.seconds)) == 4), "another conversation's stay")
        self.chat = first_chat.replace("0", "c", 1)
        self.joined(session="s-1")
        self.assertEqual(sleeping(self.seconds), [])
        self.assertIsNone(self.keeper_of(first_chat))

    def test_what_is_left_can_be_ended_without_a_new_one(self):
        first = self.joined()
        first.do("commands", seconds=self.seconds)
        first.drop()
        relay = self.run_relay(wants="end")
        self.assertEqual(relay.wait_type("ended"), {"type": "ended"})
        self.assertEqual(sleeping(self.seconds), [])
        self.assertIsNone(self.keeper_of())

    def test_only_the_one_that_was_meant_is_ended(self):
        first = self.joined()
        second = self.joined()
        self.run_relay(wants="end", run=first.run).wait_type("ended")
        self.assertEqual(second.do("echo", word="on"), {"word": "on"})
        self.run_relay(wants="end", run=second.run).wait_type("ended")
        self.assertIsNone(self.keeper_of())

    def test_it_answers_what_is_asked_while_no_program_runs(self):
        with open(os.path.join(self.work, "notes.md"), "w"):
            pass
        relay = self.run_relay(wants="ask")
        relay.wait_type("ready")
        relay.write({"type": "list_files", "requestId": "q-1", "query": "note"})
        files = relay.wait_type("files")
        self.assertEqual((files["requestId"], [one["path"] for one in files["entries"]]), ("q-1", ["notes.md"]))
        relay.write({"type": "worktree_status", "requestId": "q-2", "path": self.work})
        self.assertEqual(relay.wait_type("worktree_status")["requestId"], "q-2")
        self.assertIsNone(self.keeper_of())
        relay.process.stdin.close()
        self.assertEqual(relay.end(), (0, b""))

    def test_it_hears_a_signal_whichever_of_its_threads_gets_it(self):
        relay = self.joined()
        relay.do("echo", word="up")
        keeper = self.keeper_of()
        thread = max(int(name) for name in os.listdir(f"/proc/{keeper}/task"))
        ctypes.CDLL(None).tgkill(keeper, thread, signal.SIGTERM)
        self.assertEqual(relay.wait_type("exited")["code"], 0)

    def test_one_that_is_dead_is_not_waited_for(self):
        def take_the_dead():
            ctypes.CDLL(None).prctl(PARTS["PR_SET_CHILD_SUBREAPER"], 0, 0, 0, 0)
            with contextlib.suppress(ChildProcessError):
                while os.waitpid(-1, os.WNOHANG)[0]:
                    pass

        # This program has the keeper for a child, and takes it only then.
        PARTS["adopt_all"]()
        self.addCleanup(take_the_dead)
        relay, began = self.joined(), time.monotonic()
        self.run_relay(wants="end", run=relay.run).wait_type("ended")
        self.assertLess(time.monotonic() - began, PARTS["END_WAIT_S"] / 2)

    def test_the_dead_do_not_pile_up(self):
        relay = self.joined()
        relay.do("commands", seconds=1.5)

        def dead():
            keeper = self.keeper_of()
            known = ((pid, PARTS["stat_of"](pid)) for pid in PARTS["every_process"]())
            return [pid for pid, stat in known if stat and stat[1] == keeper and stat[0] == b"Z"]

        self.assertTrue(self.soon(lambda: not sleeping(1.5)))
        self.assertTrue(self.soon(lambda: not dead(), 6))
        self.assertEqual(relay.do("echo", still=1), {"still": 1})


class TrustTest(RelayTest):
    def not_trusted(self, folder, **init):
        relay = self.run_relay(cwd=folder, **init)
        failed = {"type": "failed", "reason": "not_trusted", "message": init.get("worksIn", folder), "said": None}
        self.assertEqual(relay.wait_type("failed"), failed)
        self.assertEqual(relay.end(), (0, b""))
        self.assertIsNone(self.keeper_of())

    def test_nothing_starts_in_a_folder_nobody_said_yes_to(self):
        below = os.path.join(self.work, "below")
        os.makedirs(below)
        self.not_trusted(below)
        self.not_trusted(self.work, worksIn=below)
        self.not_trusted(self.folder)

    def test_a_yes_is_kept_where_agy_keeps_it_and_asked_for_once(self):
        self.trusts("/elsewhere")
        self.not_trusted(self.work)
        self.assertEqual(self.joined(trustsFolder=True).do("echo", word="hi"), {"word": "hi"})
        with open(self.settings, encoding="utf-8") as file:
            kept = {"modelProvider": "gemini", "trustedWorkspaces": ["/elsewhere", self.work]}
            self.assertEqual(json.load(file), kept)
        self.assertEqual(self.joined().do("echo", word="hi"), {"word": "hi"})

    def test_a_worktree_of_a_trusted_project_is_the_project(self):
        inside = os.path.join(self.work, ".claude/worktrees/fix")
        os.makedirs(inside)
        self.assertEqual(self.joined(worksIn=inside).do("env", names=[])["cwd"], inside)

    def test_a_link_that_is_trusted_is_the_folder_it_leads_to(self):
        link = os.path.join(self.folder, "link")
        os.symlink(self.work, link)
        self.trusts(link)
        self.assertEqual(self.joined().do("echo", word="hi"), {"word": "hi"})

    def test_settings_that_cannot_be_read_are_said(self):
        with open(self.settings, "w", encoding="utf-8") as file:
            file.write("{ no json")
        failed = self.run_relay(trustsFolder=True).wait_type("failed")
        self.assertEqual((failed["reason"], failed["message"]), ("settings", "change"))
        self.assertIn(self.settings, failed["said"])

    def test_a_folder_that_is_gone_is_said_without_its_name(self):
        gone = os.path.join(self.work, "gone")
        self.trusts(self.work, gone)
        failed = self.run_relay(worksIn=gone).wait_type("failed")
        self.assertEqual(failed, {"type": "failed", "reason": "folder", "message": "gone", "said": None})
        relay = self.run_relay(cwd=gone)
        failed = relay.wait_type("failed")
        self.assertEqual((failed["reason"], failed["message"]), ("refused", "FileNotFoundError"))
        self.assertEqual(failed["said"], "No such file or directory")


if __name__ == "__main__":
    unittest.main()
