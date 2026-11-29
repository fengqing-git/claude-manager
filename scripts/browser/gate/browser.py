"""Launch only dedicated diagnostic profiles; never attach to a user's browser."""

from __future__ import annotations

import ctypes
from contextlib import ExitStack
import json
import os
from pathlib import Path
import signal
import socket
import struct
import subprocess
import time

from cdp import PipeClient, ProtocolError
from processes import ProcessTracker


def chrome_processes():
    output = subprocess.check_output(["/bin/ps", "-axo", "pid=,comm="], text=True)
    return {int(line.strip().split(None, 1)[0]) for line in output.splitlines()
            if "Google Chrome" in line or "Chromium" in line}


def group_members(group):
    output = subprocess.check_output(["/bin/ps", "-axo", "pid=,pgid="], text=True)
    return {int(parts[0]) for line in output.splitlines()
            if len(parts := line.split()) == 2 and int(parts[1]) == group}


class Browser:
    def __init__(self, chrome: Path, launcher: Path, profile: Path, run: Path,
                 configuration=None, network_endpoint=None):
        if not profile.is_dir() or profile.is_symlink() or profile.stat().st_mode & 0o077:
            raise ValueError("A private dedicated profile is required")
        if (configuration is not None) != (network_endpoint is not None):
            raise ValueError("Both private managed endpoints are required")
        self.process = None
        self.client = None
        self.forced_cleanup = False
        self.remaining = []
        self.control = None
        self.managed = configuration is not None
        self.startup_observed = False
        self.tracker = ProcessTracker(chrome, profile)
        self.before = set(self.tracker.before)
        self.owned_pids = set()
        self.log_path = run / "browser-stderr.log"
        temporary = profile / "tmp"
        temporary.mkdir(mode=0o700, exist_ok=True)
        environment = {
            "HOME": str(profile), "TMPDIR": str(temporary) + "/",
            "PATH": "/usr/bin:/bin", "LANG": "en_US.UTF-8",
            "BREAKPAD_DUMP_LOCATION": str(profile / "crashpad"),
        }
        with ExitStack() as failed, ExitStack() as child_sources:
            self.log = failed.enter_context(self.log_path.open("xb"))
            os.chmod(self.log_path, 0o600)
            receive, child_write = os.pipe()
            failed.callback(os.close, receive)
            child_sources.callback(os.close, child_write)
            child_read, send = os.pipe()
            child_sources.callback(os.close, child_read)
            failed.callback(os.close, send)
            inherited = [child_read, child_write]
            handles = ["-", "-"]
            switches = ["--user-data-dir=" + str(profile), "--remote-debugging-pipe"]
            if self.managed:
                self.control, control_child = socket.socketpair()
                failed.enter_context(self.control)
                child_sources.enter_context(control_child)
                child_sources.enter_context(network_endpoint)
                self.control.settimeout(10)
                inherited.extend([control_child.fileno(), network_endpoint.fileno()])
                handles = [str(control_child.fileno()), str(network_endpoint.fileno())]
                switches += ["--cm-browser-control-handle=5", "--cm-browser-network-handle=6"]
            else:
                switches += ["--no-first-run", "--no-default-browser-check",
                             "--disable-background-networking", "--disable-component-update",
                             "--disable-sync", "--no-pings", "--use-mock-keychain", "about:blank"]
            arguments = [str(launcher), str(child_read), str(child_write), *handles, "--",
                         str(chrome), *switches]
            self.process = subprocess.Popen(
                arguments, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=self.log, pass_fds=tuple(inherited),
                close_fds=True, start_new_session=True, env=environment,
            )
            failed.callback(self._abort_launch)
            self.client = PipeClient(receive, send)
            if self.managed:
                self.send_control(configuration)
            failed.pop_all()

    def _abort_launch(self):
        if self.process is not None and self.process.poll() is None:
            try:
                os.killpg(self.process.pid, signal.SIGTERM)
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(self.process.pid, signal.SIGKILL)
                    self.process.wait(timeout=5)
            except ProcessLookupError:
                self.process.wait(timeout=5)

    def send_control(self, message):
        if self.control is None:
            raise ProtocolError("No managed control endpoint")
        frame = json.dumps(message, separators=(",", ":")).encode()
        if not 0 < len(frame) <= 65536:
            raise ProtocolError("Invalid managed frame size")
        self.control.sendall(struct.pack(">I", len(frame)) + frame)

    def new_tab(self, url="about:blank"):
        if self.managed:
            if not self.startup_observed:
                # Component builds can spend over 20 seconds in cold dyld validation.
                self.client.call("Browser.getVersion", timeout=90)
                self.startup_observed = True
            before = {row["targetId"] for row in self.client.call("Target.getTargets")["targetInfos"]}
            self.send_control({"v": 1, "op": "open", "url": url})
            deadline = time.monotonic() + 20
            target = None
            while time.monotonic() < deadline:
                targets = self.client.call("Target.getTargets")["targetInfos"]
                matches = [row["targetId"] for row in targets if row["type"] == "page" and
                           row["url"] == url and row["targetId"] not in before]
                if matches:
                    target = matches[0]
                    break
                time.sleep(0.05)
            if target is None:
                raise TimeoutError("Managed open did not create the requested native tab")
        else:
            target = self.client.call("Target.createTarget", {"url": url})["targetId"]
        session = self.client.call("Target.attachToTarget", {
            "targetId": target, "flatten": True,
        })["sessionId"]
        return target, session

    def wait_document(self, session, expected_url):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            try:
                state = self.client.evaluate(
                    "({ready: document.readyState === 'complete', url: location.href})", session)
                if state["ready"] and state["url"] == expected_url:
                    return
            except ProtocolError:
                # Navigation can replace the initial about:blank execution context.
                pass
            time.sleep(0.05)
        raise TimeoutError("Dedicated page did not become ready")

    def sandbox_observation(self):
        library = ctypes.CDLL("/usr/lib/system/libsystem_sandbox.dylib")
        library.sandbox_check.restype = ctypes.c_int
        deadline = time.monotonic() + 15
        while True:
            processes = self.client.call("SystemInfo.getProcessInfo")["processInfo"]
            rows = []
            self.owned_pids.update(group_members(self.process.pid))
            for process in processes:
                pid = process["id"]
                if type(pid) is not int or pid <= 0 or pid in self.before:
                    raise ProtocolError("Unexpected process ownership in dedicated browser")
                self.owned_pids.add(pid)
                rows.append({"pid": pid, "role": process["type"],
                             "sandbox_check": library.sandbox_check(
                                 ctypes.c_int(pid), ctypes.c_void_p(), ctypes.c_int(0))})
            pending = [row for row in rows if row["role"].lower() in {"renderer", "gpu"}
                       and row["sandbox_check"] != 1]
            if not pending:
                self.tracker.observe(self.process.pid, self.owned_pids)
                return rows
            if time.monotonic() >= deadline:
                raise ProtocolError("A native renderer/GPU did not enter its sandbox")
            time.sleep(0.05)

    def close(self):
        if self.process is None:
            return
        try:
            self.tracker.observe(self.process.pid, self.owned_pids)
            if self.process.poll() is None:
                try:
                    if self.managed:
                        self.send_control({"v": 1, "op": "close"})
                    else:
                        self.client.call("Browser.close", timeout=5)
                except (OSError, ProtocolError, TimeoutError):
                    pass
                try:
                    self.process.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    self.forced_cleanup = True
                    # The new session belongs solely to this diagnostic launch.
                    os.killpg(self.process.pid, signal.SIGTERM)
                    try:
                        self.process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        os.killpg(self.process.pid, signal.SIGKILL)
                        self.process.wait(timeout=5)
        finally:
            self.client.close()
            if self.control:
                self.control.close()
            self.log.close()
            self.remaining, self.missing_preexisting = self.tracker.drain(
                self.process.pid, self.owned_pids)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
