"""Observe dedicated browser ownership without signalling unrelated processes."""

from __future__ import annotations

from pathlib import Path
import re
import subprocess
import time


def inventory():
    output = subprocess.check_output(
        ["/bin/ps", "-axo", "pid=,ppid=,pgid=,lstart=,comm="], text=True)
    processes = {}
    for line in output.splitlines():
        parts = line.split(None, 8)
        if len(parts) != 9 or not all(part.isdigit() for part in parts[:3]):
            continue
        pid, parent, group = map(int, parts[:3])
        processes[pid] = {"pid": pid, "parent": parent, "group": group,
                          "started": " ".join(parts[3:8]), "executable": parts[8]}
    return processes


def identity(process):
    return process["pid"], process["started"], process["executable"]


def is_browser(process):
    return "Google Chrome" in process["executable"] or "Chromium" in process["executable"]


class ProcessTracker:
    def __init__(self, core: Path, profile: Path):
        self.before = {pid: identity(process) for pid, process in inventory().items() if is_browser(process)}
        self.bundle = core.parents[2].resolve()
        self.output = self.bundle.parent
        self.profile = str(profile.resolve())
        self.owned = {}
        self.inspected = set()
        self.drain_seconds = None

    def _profile_owned(self, process):
        executable = Path(process["executable"])
        if not executable.is_absolute():
            return False
        try:
            resolved = executable.resolve(strict=True)
        except OSError:
            return False
        if not (resolved.is_relative_to(self.bundle) or
                resolved == self.output / "chrome_crashpad_handler"):
            return False
        try:
            command = subprocess.run(["/bin/ps", "-ww", "-p", str(process["pid"]), "-o", "command="],
                                     capture_output=True, text=True, timeout=2, check=True).stdout
        except (OSError, subprocess.SubprocessError):
            return False
        # Only fresh candidate processes are inspected; command contents are never retained.
        prefix = r"(?:^|\s)--(?:user-data-dir|database|metrics-dir|crash-dumps-dir)="
        return re.search(prefix + re.escape(self.profile) + r"(?:/[^\s]*)?(?:\s|$)", command) is not None

    def observe(self, group, known=()):
        current = inventory()
        known = set(known)
        for pid, process in current.items():
            key = identity(process)
            if self.before.get(pid) == key:
                continue
            if process["group"] == group or (pid in known and pid not in self.owned):
                self.owned[pid] = key
            elif key not in self.inspected:
                self.inspected.add(key)
                if self._profile_owned(process):
                    self.owned[pid] = key
        return current

    def drain(self, group, known=(), timeout=15):
        started = time.monotonic()
        deadline = started + timeout
        while True:
            current = self.observe(group, known)
            remaining = sorted(pid for pid, key in self.owned.items()
                               if pid in current and identity(current[pid]) == key)
            if not remaining or time.monotonic() >= deadline:
                self.drain_seconds = round(time.monotonic() - started, 3)
                missing = sorted(pid for pid, key in self.before.items()
                                 if pid not in current or identity(current[pid]) != key)
                return remaining, missing
            time.sleep(0.05)
