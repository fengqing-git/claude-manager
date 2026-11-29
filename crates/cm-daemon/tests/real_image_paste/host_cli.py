"""Drive exactly one owned macOS cm CLI PTY; never read or write the pasteboard here."""

import hashlib
import json
import os
from pathlib import Path
import pty
import re
import select
import stat
import struct
import subprocess
import sys
import termios
import fcntl
import time

ANSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\].*?(?:\x07|\x1b\\)", re.DOTALL)
CHIP = re.compile(rb"\[Image\s*(?:#\s*)?1\]")


def reply(value):
    print(json.dumps(value, separators=(",", ":")), flush=True)


def line():
    data = sys.stdin.buffer.readline(32769)
    if not data.endswith(b"\n") or len(data) > 32768:
        raise ValueError("invalid_control_line")
    value = json.loads(data)
    if type(value) is not dict:
        raise ValueError("invalid_control_object")
    return value


class OwnedCli:
    def __init__(self, config):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        root = Path(config["root"])
        env = {"PATH": "/usr/bin:/bin", "TERM": "xterm-256color", "LANG": "en_US.UTF-8",
               "CM_HOME": str(root / "data"), "CM_PROFILE": "dev",
               "CM_USER_HOME": str(root / "host-home"),
               "CM_DAEMON_BIN": str(root / "must-not-autostart-daemon")}
        self.process = subprocess.Popen(
            [config["program"], "claude", config["instance"], "--", *config["args"]],
            cwd=config["cwd"], env=env, stdin=slave, stdout=slave, stderr=slave,
            start_new_session=True, close_fds=True)
        os.close(slave)
        self.output = bytearray()
        self.query_tail = b""
        self.eof = False

    def read(self, delay=0.05):
        if not select.select([self.master], [], [], delay)[0]:
            return
        try:
            data = os.read(self.master, 65536)
        except OSError:
            self.eof = True
            return
        if not data:
            self.eof = True
            return
        if len(self.output) + len(data) > 2 * 1024 * 1024:
            raise ValueError("pty_output_limit")
        query = self.query_tail + data
        self.query_tail = query[-3:]
        if b"\x1b[6n" in query:
            os.write(self.master, b"\x1b[1;1R")
        self.output.extend(data)

    def plain(self):
        return ANSI.sub(b"", self.output)

    def wait(self, predicate, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.read()
            if predicate(self.plain()):
                return
            if self.eof or self.process.poll() is not None:
                raise ValueError("owned_cli_ended_early")
        raise ValueError("owned_cli_checkpoint_timeout")

    def close(self):
        if self.process.poll() is None:
            os.write(self.master, b"\x03/exit\r")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and (self.process.poll() is None or not self.eof):
            self.read()
        ended = self.process.poll() is not None
        code = self.process.wait(timeout=1) if ended else None
        os.close(self.master)
        return {"normalExit": ended and code == 0, "exit": code, "eof": self.eof}


def validate(config):
    if set(config) != {"program", "sha256", "root", "cwd", "instance", "args"}:
        raise ValueError("invalid_fixture_config")
    program = Path(config["program"])
    meta = program.lstat()
    if not program.is_absolute() or not stat.S_ISREG(meta.st_mode) or meta.st_size > 128 * 1024 * 1024:
        raise ValueError("invalid_host_cli")
    if any(part.endswith(".app") for part in program.parts):
        raise ValueError("host_cli_must_honor_private_overrides")
    if hashlib.sha256(program.read_bytes()).hexdigest() != config["sha256"]:
        raise ValueError("host_cli_hash_mismatch")
    root, cwd = Path(config["root"]), Path(config["cwd"])
    if root.resolve(strict=True) != root or cwd != root / "project" or not cwd.is_dir():
        raise ValueError("invalid_private_project")
    if re.fullmatch(r"cm-real-image-[0-9a-f]{32}\.noindex", root.name) is None:
        raise ValueError("invalid_private_root")
    if re.fullmatch(r"[0-9a-f-]{36}", config["instance"]) is None:
        raise ValueError("invalid_fixture_account")
    if type(config["args"]) is not list or len(config["args"]) > 32 or any(type(arg) is not str or len(arg) > 4096 for arg in config["args"]):
        raise ValueError("invalid_isolated_cli_arguments")


def run():
    if sys.platform != "darwin":
        raise ValueError("requires_macos")
    config = line()
    validate(config)
    cli = OwnedCli(config)
    failure = None
    try:
        cli.wait(lambda text: "❯".encode() in text, 90)
        reply({"stage": "host_ready", "pid": cli.process.pid})
        if line() != {"op": "paste"}:
            raise ValueError("expected_paste")
        os.write(cli.master, b"\x16")
        cli.wait(lambda text: CHIP.search(text) is not None or b"No image found in clipboard" in text, 30)
        if b"No image found in clipboard" in cli.plain():
            raise ValueError("empty_clipboard_message")
        reply({"stage": "chip", "imageOne": True, "submitted": False,
               "nativeControlVByte": 22, "emptyClipboardMessage": False})
        if line() != {"op": "finish"}:
            raise ValueError("expected_finish")
    except BaseException as error:
        failure = str(error) if isinstance(error, ValueError) else type(error).__name__
    finally:
        closed = cli.close()
        reply({"stage": "host_finished", "failure": failure, **closed})
    if failure is not None or not closed["normalExit"] or not closed["eof"]:
        raise SystemExit(1)


if __name__ == "__main__":
    try:
        run()
    except Exception as error:
        reply({"stage": "host_failed", "failure": type(error).__name__})
        raise SystemExit(1)
