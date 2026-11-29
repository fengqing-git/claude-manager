"""Explicitly invoked isolated Linux Claude image semantics probe; never imports user config."""

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import stat
import struct
import subprocess
import sys
import termios
import time
import uuid

from image_api import ANSWER, DUMMY_KEY, FixtureApi, images
from image_png import create, fingerprint

ANSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\].*?(?:\x07|\x1b\\)", re.DOTALL)


def save(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def environment(root, api):
    return {
        "PATH": "/usr/local/bin:/usr/bin:/bin",
        "TMPDIR": str(root / "tmp"),
        "LANG": "C.UTF-8",
        "TERM": "xterm-256color",
        "COLORTERM": "truecolor",
        "CLAUDE_CONFIG_DIR": str(root / "config"),
        "ANTHROPIC_API_KEY": DUMMY_KEY,
        "ANTHROPIC_BASE_URL": api.url,
        "HTTP_PROXY": api.url,
        "HTTPS_PROXY": api.url,
        "ALL_PROXY": api.url,
        "NO_PROXY": "127.0.0.1,localhost",
        "no_proxy": "127.0.0.1,localhost",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        "DISABLE_TELEMETRY": "1",
        "DISABLE_ERROR_REPORTING": "1",
        "DISABLE_AUTOUPDATER": "1",
        "DISABLE_NON_ESSENTIAL_MODEL_CALLS": "1",
        "CLAUDE_CODE_DISABLE_TERMINAL_TITLE": "1",
    }


def flags(binary, root):
    return [str(binary), "--bare", "--setting-sources", "", "--settings", str(root / "settings.json"),
            "--strict-mcp-config", "--mcp-config", '{"mcpServers":{}}', "--tools", "Read",
            "--permission-mode", "plan", "--model", "claude-sonnet-4-6"]


class Terminal:
    def __init__(self, argv, root, env):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        self.process = subprocess.Popen(argv, stdin=slave, stdout=slave, stderr=slave,
                                        cwd=root / "cwd", env=env, start_new_session=True, close_fds=True)
        os.close(slave)
        self.output = bytearray()
        self.query_tail = b""

    def read(self, timeout=0.2):
        if not select.select([self.master], [], [], timeout)[0]:
            return b""
        try:
            data = os.read(self.master, 65536)
        except OSError:
            return b""
        self.output.extend(data)
        queries = self.query_tail + data
        self.query_tail = queries[-3:]
        if b"\x1b[6n" in queries:
            os.write(self.master, b"\x1b[1;1R")
        return data

    def ready(self, seconds):
        deadline = time.monotonic() + seconds
        quiet = time.monotonic()
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError("isolated Claude exited before its prompt")
            if self.read():
                quiet = time.monotonic()
            elif self.output and time.monotonic() - quiet > 1:
                text = ANSI.sub(b"", self.output).decode("utf-8", "replace")
                if any(phrase in text for phrase in ["Choose the text style", "trust the files in this folder", "Use this API key", "Select login method"]):
                    raise RuntimeError("isolated Claude needs an unhandled onboarding step; inspect the fixture log")
                if "❯" in text or re.search(r"(?:^|\n)> ?", text):
                    return
        raise TimeoutError("isolated Claude prompt did not settle")

    def wait(self, predicate, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.read()
            if predicate():
                return
            if self.process.poll() is not None:
                raise RuntimeError("isolated Claude exited during the image probe")
        raise TimeoutError("isolated Claude image checkpoint timed out")

    def write(self, data):
        os.write(self.master, data)

    def close(self):
        if self.process.poll() is None:
            self.write(b"\x03/exit\r")
            try:
                self.process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                if os.getpgid(self.process.pid) != self.process.pid:
                    raise RuntimeError("fixture process group ownership changed")
                os.killpg(self.process.pid, signal.SIGTERM)
                try:
                    self.process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    os.killpg(self.process.pid, signal.SIGKILL)
                    self.process.wait(timeout=3)
        os.close(self.master)


def history(root, session):
    found = []
    paths = list((root / "config").rglob(session + ".jsonl"))
    if len(paths) > 8:
        raise RuntimeError("unexpected number of fixture transcripts")
    for path in paths:
        metadata = path.lstat()
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_size > 32 * 1024 * 1024:
            raise RuntimeError("invalid fixture transcript")
        for line in path.read_text().splitlines():
            try:
                record = json.loads(line)
                found.extend(images(record.get("message", {}).get("content", [])))
            except ValueError:
                continue
    return found, [str(path.relative_to(root)) for path in paths]


def probe(binary, root, expected_version, seconds):
    os.umask(0o077)
    if not root.is_absolute() or re.fullmatch(r"/[A-Za-z0-9_./-]+", str(root)) is None:
        raise ValueError("use a new absolute ASCII fixture output path")
    root.mkdir(mode=0o700)
    for name in ["config", "cwd", "tmp"]:
        (root / name).mkdir(mode=0o700)
    api = FixtureApi()
    terminal = None
    summary = {"passed": False, "scope": {"isolatedClaudeSemantics": True, "cmImageTransport": False,
               "physicalClipboard": False, "liveAccountData": False, "externalModel": False}}
    try:
        env = environment(root, api)
        version = subprocess.run([str(binary), "--bare", "--version"], cwd=root / "cwd", env=env,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 timeout=15, check=True).stdout.decode("utf-8", "replace").strip()
        if expected_version not in version:
            raise RuntimeError("the public Claude executable version does not match the fixture")
        summary["cliVersion"] = version
        summary["cliExecutableSha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
        save(root / "settings.json", {"disableAllHooks": True, "hooks": {}, "enabledPlugins": {},
                                     "permissions": {"allow": ["Read(" + str(root / "synthetic-owned.png") + ")"]}})
        config = {"hasCompletedOnboarding": True, "lastOnboardingVersion": expected_version,
                  "theme": "dark", "customApiKeyResponses": {"approved": [DUMMY_KEY[-20:]], "rejected": []},
                  "projects": {str(root / "cwd"): {"hasTrustDialogAccepted": True, "projectOnboardingSeenCount": 1}}}
        save(root / "config/.claude.json", config)
        session = str(uuid.uuid4())
        image = root / "synthetic-owned.png"
        png = create(session)
        image.write_bytes(png)
        expected = fingerprint(png)
        summary.update(session=session, inputImage=expected)
        terminal = Terminal(flags(binary, root) + ["--session-id", session], root, env)
        terminal.ready(seconds)
        before = len(terminal.output)
        terminal.write(b"\x1b[200~" + str(image).encode("ascii") + b"\x1b[201~")
        terminal.wait(lambda: re.search(rb"\[Image\s*(?:#\s*)?1\]", ANSI.sub(b"", terminal.output[before:])) is not None, seconds)
        (root / "pre-submit.pty").write_bytes(terminal.output)
        if api.receipts:
            raise RuntimeError("a message was submitted before the fixture pressed Enter")
        summary["preSubmitImageChip"] = True
        terminal.write(b" CM_SYNTHETIC_IMAGE_ONLY\r")
        terminal.wait(lambda: bool(api.receipts) and ANSWER.encode() in ANSI.sub(b"", terminal.output), seconds)
        first = next((item for receipt in api.receipts for item in receipt["images"] if item["rgbaSha256"] == expected["rgbaSha256"]), None)
        if first is None:
            raise RuntimeError("the dummy API did not receive the synthetic image")
        terminal.close()
        (root / "first.pty").write_bytes(terminal.output)
        terminal = None
        embedded, transcripts = history(root, session)
        if not any(item["rgbaSha256"] == expected["rgbaSha256"] for item in embedded):
            raise RuntimeError("the fixture transcript does not embed the image; retain production PNGs")
        summary.update(firstApiImage=first, historyEmbedded=True, transcripts=transcripts)
        metadata = image.lstat()
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1 or image.read_bytes() != png:
            raise RuntimeError("the fixture image changed before its scoped removal")
        image.unlink()
        summary["ownedOriginalRemoved"] = not image.exists()
        previous = len(api.receipts)
        resumed = subprocess.run(flags(binary, root) + ["--resume", session, "--print", "CM_RESUME_SYNTHETIC_ONLY", "--output-format", "json"],
                                 cwd=root / "cwd", env=env, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=seconds, check=False)
        (root / "resume.stdout").write_bytes(resumed.stdout)
        (root / "resume.stderr").write_bytes(resumed.stderr)
        if resumed.returncode != 0:
            raise RuntimeError("isolated resume did not exit successfully")
        repeated = next((item for receipt in api.receipts[previous:] for item in receipt["images"] if item["rgbaSha256"] == expected["rgbaSha256"]), None)
        if repeated is None:
            raise RuntimeError("resume did not send the embedded synthetic image after removal")
        summary.update(resumeApiImage=repeated, passed=True)
    finally:
        if terminal is not None:
            terminal.close()
            (root / "failed.pty").write_bytes(terminal.output)
        summary.update(apiReceipts=api.receipts, blockedExternalRequests=api.blocked_external)
        if "cliExecutableSha256" in summary:
            summary["cliExecutableStillSame"] = hashlib.sha256(binary.read_bytes()).hexdigest() == summary["cliExecutableSha256"]
            if not summary["cliExecutableStillSame"]:
                summary["passed"] = False
        save(root / "receipt.json", summary)
        api.close()
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--claude", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--expected-version", default="2.1.316")
    parser.add_argument("--timeout", type=int, default=60)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("run this probe only inside the explicitly selected isolated Linux guest")
    if not 10 <= args.timeout <= 180:
        parser.error("timeout must be between 10 and 180 seconds")
    try:
        result = probe(args.claude.resolve(strict=True), args.output, args.expected_version, args.timeout)
        print(json.dumps({"passed": result["passed"], "receipt": str(args.output / "receipt.json")}))
        if not result["passed"]:
            raise SystemExit(1)
    except Exception as error:
        print(type(error).__name__ + ": " + str(error))
        raise SystemExit(1)
