"""Characterize an unsent image draft in one explicitly selected isolated Linux CLI."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import sys
import time
import uuid

from image_api import ANSWER, DUMMY_KEY, FixtureApi
from image_png import create, fingerprint
from image_probe import ANSI, Terminal, environment, flags, save

CHIP = re.compile(rb"\[Image\s*(?:#\s*)?1\]")


class DraftTerminal(Terminal):
    def hangup(self):
        if self.process.poll() is not None or os.getpgid(self.process.pid) != self.process.pid:
            raise RuntimeError("the fixture Claude process group is not alive and owned")
        os.killpg(self.process.pid, signal.SIGHUP)
        # Sending Ctrl+C or /exit here would change the draft being characterized.
        self.process.wait(timeout=5)
        while self.read(0):
            pass
        os.close(self.master)
        self.closed = True

    def close(self):
        if not getattr(self, "closed", False):
            super().close()
            self.closed = True

    def restored_chip(self, seconds=3):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.read(0.05)
            if self.process.poll() is not None:
                raise RuntimeError("isolated resume exited before draft inspection")
            if CHIP.search(ANSI.sub(b"", self.output)):
                return True
        return False


def probe(binary, root, version, seconds):
    os.umask(0o077)
    if not root.is_absolute() or re.fullmatch(r"/[A-Za-z0-9_./-]+", str(root)) is None:
        raise ValueError("use a new absolute ASCII fixture output path")
    root.mkdir(mode=0o700)
    for name in ["config", "cwd", "tmp"]:
        (root / name).mkdir(mode=0o700)
    api = FixtureApi()
    terminal = None
    summary = {"passed": False, "scope": {"isolatedDraftSemantics": True, "cmImageTransport": False,
               "physicalClipboard": False, "liveAccountData": False, "externalModel": False}}
    try:
        env = environment(root, api)
        actual_version = subprocess.run([str(binary), "--bare", "--version"], cwd=root / "cwd", env=env,
                                        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                        timeout=15, check=True).stdout.decode().strip()
        if version not in actual_version:
            raise RuntimeError("the public Claude executable version differs")
        summary.update(cliVersion=actual_version, cliExecutableSha256=hashlib.sha256(binary.read_bytes()).hexdigest())
        image = root / "synthetic-owned.png"
        save(root / "settings.json", {"disableAllHooks": True, "hooks": {}, "enabledPlugins": {},
                                     "permissions": {"allow": ["Read(" + str(image) + ")"]}})
        save(root / "config/.claude.json", {"hasCompletedOnboarding": True, "lastOnboardingVersion": version,
             "theme": "dark", "customApiKeyResponses": {"approved": [DUMMY_KEY[-20:]], "rejected": []},
             "projects": {str(root / "cwd"): {"hasTrustDialogAccepted": True, "projectOnboardingSeenCount": 1}}})
        session = str(uuid.uuid4())
        png = create(session)
        image.write_bytes(png)
        expected = fingerprint(png)
        summary.update(session=session, inputImage=expected)
        terminal = DraftTerminal(flags(binary, root) + ["--session-id", session], root, env)
        terminal.ready(seconds)
        terminal.write(b"CM_DRAFT_BASELINE_ONLY\r")
        terminal.wait(lambda: len(api.receipts) == 1 and ANSWER.encode() in ANSI.sub(b"", terminal.output), seconds)
        if any(receipt["images"] for receipt in api.receipts):
            raise RuntimeError("the baseline unexpectedly contained an image")
        before = len(terminal.output)
        terminal.write(b"\x1b[200~" + str(image).encode("ascii") + b"\x1b[201~")
        terminal.wait(lambda: CHIP.search(ANSI.sub(b"", terminal.output[before:])) is not None, seconds)
        summary["unsentChipBeforeHangup"] = True
        terminal.hangup()
        (root / "unsent-before-hangup.pty").write_bytes(terminal.output)
        summary["firstHangupReturnCode"] = terminal.process.returncode
        terminal = None
        if len(api.receipts) != 1:
            raise RuntimeError("the unsent image was unexpectedly submitted")
        metadata = image.lstat()
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1 or image.read_bytes() != png:
            raise RuntimeError("the original image is not intact before baseline draft restoration")
        terminal = DraftTerminal(flags(binary, root) + ["--resume", session], root, env)
        terminal.ready(seconds)
        restored = terminal.restored_chip()
        summary["draftRestoredWithOriginal"] = restored
        (root / "draft-with-original.pty").write_bytes(terminal.output)
        terminal.hangup()
        terminal = None
        if not restored:
            summary.update(passed=True, cleanupSafeOnSessionEnd=True,
                           reason="the CLI does not restore this unsent image after a PTY-style SIGHUP, even with the original present")
        else:
            metadata = image.lstat()
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1 or image.read_bytes() != png:
                raise RuntimeError("the fixture original image changed")
            image.rename(root / "preserved-original.png")
            summary["originalPathAbsent"] = not image.exists()
            terminal = DraftTerminal(flags(binary, root) + ["--resume", session], root, env)
            terminal.ready(seconds)
            restored_without_file = terminal.restored_chip()
            summary["draftRestoredWithoutOriginal"] = restored_without_file
            (root / "draft-without-original.pty").write_bytes(terminal.output)
            if restored_without_file:
                previous = len(api.receipts)
                terminal.write(b" CM_UNSENT_DRAFT_SYNTHETIC_ONLY\r")
                terminal.wait(lambda: len(api.receipts) > previous and ANSWER.encode() in ANSI.sub(b"", terminal.output), seconds)
                found = next((item for receipt in api.receipts[previous:] for item in receipt["images"]
                              if item["rgbaSha256"] == expected["rgbaSha256"]), None)
                if found is None:
                    raise RuntimeError("restored draft did not send the expected synthetic pixels")
                summary.update(draftApiImage=found, cleanupSafeOnSessionEnd=True)
            else:
                summary["cleanupSafeOnSessionEnd"] = False
            summary["passed"] = True
    finally:
        if terminal is not None:
            terminal.close()
            (root / "final.pty").write_bytes(terminal.output)
        summary.update(apiReceipts=api.receipts, blockedExternalRequests=api.blocked_external)
        if "cliExecutableSha256" in summary:
            summary["cliExecutableStillSame"] = hashlib.sha256(binary.read_bytes()).hexdigest() == summary["cliExecutableSha256"]
            summary["passed"] = summary["passed"] and summary["cliExecutableStillSame"]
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
    if sys.platform != "linux" or not 10 <= args.timeout <= 180:
        parser.error("requires the selected isolated Linux guest and a timeout between 10 and 180 seconds")
    try:
        result = probe(args.claude.resolve(strict=True), args.output, args.expected_version, args.timeout)
        print(json.dumps({"passed": result["passed"], "receipt": str(args.output / "receipt.json")}))
        raise SystemExit(0 if result["passed"] else 1)
    except Exception as error:
        print(type(error).__name__ + ": " + str(error))
        raise SystemExit(1)
