"""The relay run as the daemon runs it, in a folder and a home made for one test, with a made-up agy
(fake_agy.py), for the tests that look at what it says and at what it leaves behind. Loaded by them
after assemble.py."""

import base64
import itertools
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest

IS_LINUX = sys.platform == "linux"
numbers = itertools.count(1)


def changed(source, **values):
    """The program with some of its limits, or of the places it looks at, set to something else."""
    lines = source.split("\n")
    for name, value in values.items():
        found = [index for index, line in enumerate(lines) if line.startswith(f"{name} = ")]
        assert found, name
        for index in found:
            lines[index] = f"{name} = {value!r}"
    return "\n".join(lines)


def sleeping(seconds):
    """The processes that still wait that many seconds: a number no other test takes."""
    said = subprocess.run(["ps", "-eo", "pid,stat,args"], capture_output=True, text=True, check=True).stdout
    rows = [row.split(None, 2) for row in said.splitlines()[1:]]
    is_one = lambda args: args == f"sleep {seconds}" or f"time.sleep({seconds})" in args  # noqa: E731
    return [int(pid) for pid, state, args in rows if is_one(args) and not state.startswith("Z")]


class Running:
    """One relay, and what it wrote so far: the app's own messages and agy's lines, apart."""

    def __init__(self, source, environment, init, is_read=True):
        self.process = subprocess.Popen(
            [sys.executable, "-I", "-c", LOADER],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=environment,
        )
        self.told, self.lines, self.longest = [], {}, 0
        self.changed = threading.Condition()
        self.is_over, self.is_acknowledged = False, True
        self.joiner, self.wrote = PARTS["Joiner"](), 0
        self.write_raw(json.dumps(source).encode() + b"\n")
        self.write(init)
        if is_read:
            self.start_reading()

    def start_reading(self):
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for raw in self.process.stdout:
            # Half a line is none, for the daemon too.
            if not raw.endswith(b"\n"):
                break
            with self.changed:
                self.longest = max(self.longest, len(raw))
                if raw.startswith(b"{"):
                    self.told.append(json.loads(raw))
                elif (whole := self.joiner.take(raw[:-1])) is not None:
                    self.lines[whole[0]] = whole[1]
                    if self.is_acknowledged:
                        self.write({"type": "read", "n": whole[0]})
                self.changed.notify_all()
        with self.changed:
            self.is_over = True
            self.changed.notify_all()

    def write_raw(self, data):
        try:
            self.process.stdin.write(data)
            self.process.stdin.flush()
        except BrokenPipeError:
            pass

    def write(self, message):
        self.write_raw(json.dumps(message).encode() + b"\n")

    def ask(self, method, number=None, **params):
        """A line for agy, with its number; the answer has the same."""
        self.wrote = number or self.wrote + 1
        line = json.dumps({"jsonrpc": "2.0", "id": self.wrote, "method": method, "params": params}).encode()
        self.write_raw(PARTS["numbered"](self.wrote, line))
        return self.wrote

    def until(self, find, timeout=20):
        with self.changed:
            self.changed.wait_for(lambda: find() or self.is_over, timeout)
            found = find()
        if not found:
            told = [str(one)[:200] for one in self.told]
            raise AssertionError(f"not among {told} and {len(self.lines)} lines")
        return found

    def wait_type(self, kind):
        return self.until(lambda: [one for one in self.told if one["type"] == kind])[0]

    def answer(self, number):
        """What agy answered to the line of that number."""

        def look():
            read = (json.loads(line) for line in self.lines.values() if b'"result"' in line)
            return [one["result"] for one in read if one.get("id") == number]

        return self.until(look)[0]

    def do(self, method, **params):
        return self.answer(self.ask(method, **params))

    def end(self, timeout=20):
        """(its exit code, what it printed on stderr) once it ended by itself."""
        code = self.process.wait(timeout)
        with self.changed:
            self.changed.wait_for(lambda: self.is_over, timeout)
        return code, self.process.stderr.read()

    def drop(self):
        """As when the channel to this Linux breaks."""
        self.process.kill()
        self.process.wait()
        with self.changed:
            self.changed.wait_for(lambda: self.is_over, 20)

    def close(self):
        self.process.kill()
        self.process.wait()
        for pipe in (self.process.stdin, self.process.stdout, self.process.stderr):
            try:
                pipe.close()
            except OSError:
                pass


PARTS = {"__name__": "relay_parts"}
exec(compile(SOURCE, "relay", "exec"), PARTS)  # noqa: S102


@unittest.skipUnless(IS_LINUX, "it runs in the account's Linux alone")
class RelayTest(unittest.TestCase):
    def setUp(self):
        # Short: a socket's path has to fit in some 100 bytes.
        self.folder = os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
        self.addCleanup(shutil.rmtree, self.folder, ignore_errors=True)
        self.home, self.work = os.path.join(self.folder, "h"), os.path.join(self.folder, "w")
        self.settings = os.path.join(self.home, ".gemini/antigravity-cli/settings.json")
        for folder in (os.path.dirname(self.settings), self.work):
            os.makedirs(folder)
        self.trusts(self.work)
        self.environment = {**os.environ, "HOME": self.home}
        number = next(numbers)
        self.chat = f"{os.getpid():016x}{number:016x}"
        # How long the commands of this test wait, by which they are known.
        self.seconds = 1_000_000 + os.getpid() * 100 + number
        self.key_file = os.path.join(self.folder, "key")
        program = os.path.join(HERE, "../../../../crates/cm-instance/src/agy/settings.py")
        settings = os.path.join(self.folder, "agy-settings")
        with open(settings, "w", encoding="utf-8") as file:
            file.write(f'#!/bin/sh\nexec {sys.executable} -I "{program}" "$@"\n')
        os.chmod(settings, 0o755)
        fake = os.path.join(HERE, "fake_agy.py")
        self.source = changed(SOURCE, LAUNCHER=fake, SETTINGS_PROGRAM=settings, KEY_FILE=self.key_file)

    def trusts(self, *folders):
        with open(self.settings, "w", encoding="utf-8") as file:
            json.dump({"modelProvider": "gemini", "trustedWorkspaces": folders}, file)

    def run_relay(self, source=None, is_read=True, **init):
        init = {"type": "init", "wants": "new", "chat": self.chat, "cwd": self.work, **init}
        relay = Running(source or self.source, self.environment, init, is_read)
        self.addCleanup(relay.close)
        if init["wants"] == "new":
            self.addCleanup(self.stop_keeper, init["chat"])
        return relay

    def joined(self, **init):
        relay = self.run_relay(**init)
        relay.run = relay.wait_type("joined")["run"]
        return relay

    def rejoin(self, before, read=None):
        """The app comes back to the keeper it had, with what it read so far."""
        read = max(before.lines, default=0) if read is None else read
        relay = self.run_relay(wants="join", run=before.run, read=read)
        relay.run, relay.wrote = before.run, before.wrote
        return relay

    def socket_of(self, chat):
        return os.path.join(self.home, ".cache/cm/agy", chat)

    def keeper_of(self, chat=None):
        """The process of the conversation's keeper; None without one."""
        import socket

        with socket.socket(socket.AF_UNIX) as connection:
            try:
                connection.connect(self.socket_of(chat or self.chat))
            except OSError:
                return None
            return PARTS["peer_of"](connection)

    def stop_keeper(self, chat):
        pid = self.keeper_of(chat)
        if pid is not None:
            os.kill(pid, signal.SIGKILL)
        PARTS["end_all"](lambda: PARTS["marked"](chat))

    def soon(self, is_so, timeout=10):
        deadline = time.monotonic() + timeout
        while not is_so() and time.monotonic() < deadline:
            time.sleep(0.02)
        return is_so()


def raw(data):
    return {"data": base64.b64encode(data).decode()}
