"""Launch only the cloned gate Core using four private Windows pipe endpoints."""

from __future__ import annotations

from contextlib import ExitStack
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import time
from urllib.parse import urlsplit

from profiles import check_account
from win_broker import DiagnosticBroker
from win_cdp import PipeClient, ProtocolError


def validate_configuration(configuration):
    if (not isinstance(configuration, dict) or set(configuration) != {
            "v", "op", "account", "name", "color", "algorithm", "seed", "url",
            "language", "timezone", "geo_latitude", "geo_longitude", "geo_accuracy"} or
            type(configuration["v"]) is not int or configuration["v"] != 1 or
            configuration["op"] != "configure" or type(configuration["algorithm"]) is not int or
            configuration["algorithm"] not in (1, 2)):
        raise ValueError("Exact managed diagnostic configuration required")
    check_account(configuration["account"])
    name = configuration["name"]
    if not isinstance(name, str) or not 1 <= len(name) <= 120 or any(ord(char) < 32 or ord(char) == 127 for char in name):
        raise ValueError("Invalid diagnostic account name")
    if (not isinstance(configuration["color"], str) or not re.fullmatch(r"#[0-9A-Fa-f]{6}", configuration["color"]) or
            not isinstance(configuration["seed"], str) or not re.fullmatch(r"[0-9a-f]{64}", configuration["seed"])):
        raise ValueError("Invalid diagnostic identity fields")
    validate_url(configuration["url"])
    if (not isinstance(configuration["language"], str)
            or not re.fullmatch(r"[a-z]{2,3}(?:-(?:[A-Z]{2}|[0-9]{3}))?", configuration["language"])
            or not isinstance(configuration["timezone"], str)
            or not re.fullmatch(r"[A-Za-z0-9_+/-]{1,64}", configuration["timezone"])):
        raise ValueError("Invalid account regional settings")
    values = tuple(configuration[key] for key in ("geo_latitude", "geo_longitude", "geo_accuracy"))
    if any(value is not None for value in values):
        if (not all(type(value) in (int, float) and math.isfinite(value) for value in values)
                or not -90 <= values[0] <= 90 or not -180 <= values[1] <= 180 or values[2] <= 0):
            raise ValueError("Invalid proxy geolocation")


def validate_url(url):
    if (not isinstance(url, str) or not 1 <= len(url) <= 8192 or
            any(ord(char) <= 32 or ord(char) == 127 for char in url)):
        raise ValueError("Invalid diagnostic URL")
    parts = urlsplit(url)
    if parts.scheme not in {"http", "https"} or not parts.hostname or parts.username is not None or parts.password is not None:
        raise ValueError("Diagnostic URL requires an ordinary HTTP(S) origin")
    return url


def command_line(profile: Path, endpoints):
    if len(endpoints) != 4:
        raise ValueError("Exactly four private endpoints required")
    values = [endpoint.handle for endpoint in endpoints]
    if any(type(value) is not int or not 0 < value <= 0xffffffff for value in values) or len(set(values)) != 4:
        raise ValueError("Canonical distinct uint32 Windows HANDLEs required")
    if not profile.is_absolute():
        raise ValueError("An absolute dedicated diagnostic profile is required")
    return subprocess.list2cmdline([
        "--user-data-dir=" + str(profile), "--remote-debugging-pipe",
        "--remote-debugging-io-pipes=" + str(values[0]) + "," + str(values[1]),
        "--cm-browser-control-handle=" + str(values[2]),
        "--cm-browser-network-handle=" + str(values[3]),
    ])


def network_broker(root, endpoint, account, *, port=None, tls=False, rust_proxy=None):
    if rust_proxy is None:
        return DiagnosticBroker(endpoint, port=port, tls=tls)
    if port is not None or tls:
        raise ValueError("The actual Rust transport cannot select a Python fixture route")
    from win_rust_broker import RustBroker
    return RustBroker(root, endpoint, account, rust_proxy)


class Browser:
    def __init__(self, native, console_sid, directory, launch, configuration, *, port=None, tls=False, rust_proxy=None):
        validate_configuration(configuration)
        profile = directory / "profile"
        if (directory != native.root / "state/profiles" / configuration["account"] or not profile.is_dir() or
                profile.is_symlink() or profile.lstat().st_file_attributes & 0x400):
            raise ValueError("An owned native account profile is required")
        self.native, self.core, self.client, self.control, self.broker = native, None, None, None, None
        self.closed, self.started = False, False
        self.report = {"cleanup": None, "production_cm_netstack_used": False,
                       "network_backend": "rust_controlled_proxy" if rust_proxy is not None else "python_fixture"}
        with ExitStack() as failed, ExitStack() as child_sources:
            pairs = []
            for asynchronous in (False, False, True, True):
                server, client = native.api.local_pair(console_sid, asynchronous)
                pairs.append((server, client))
                failed.callback(server.close)
                child_sources.callback(client.close)
            self.control = pairs[2][0]
            self.client = PipeClient(pairs[1][0], pairs[0][0])
            self.broker = network_broker(native.root, pairs[3][0], configuration["account"],
                                         port=port, tls=tls, rust_proxy=rust_proxy)
            self.broker.__enter__()
            failed.callback(self.broker.close)
            endpoints = [pair[1] for pair in pairs]
            self.core = native.spawn(command_line(profile, endpoints), endpoints, launch / "browser-stderr.log")
            failed.callback(self.core.close)
            failed.callback(self.control.close)
            self.send_control(configuration)
            failed.pop_all()

    def send_control(self, value):
        data = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
        if not 0 < len(data) <= 65536:
            raise ProtocolError("Invalid diagnostic control frame")
        self.control.write_all(struct.pack(">I", len(data)) + data, 8)

    def start(self):
        if not self.started:
            version = self.client.call("Browser.getVersion", timeout=90)
            self.report["version"] = version
            self.started = True
        return self.report["version"]

    def new_tab(self, url):
        validate_url(url)
        self.start()
        before = {row["targetId"] for row in self.client.call("Target.getTargets")["targetInfos"]}
        self.send_control({"v": 1, "op": "open", "url": url})
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            targets = self.client.call("Target.getTargets")["targetInfos"]
            matches = [row["targetId"] for row in targets if row.get("type") == "page" and
                       row.get("url") == url and row["targetId"] not in before]
            if matches:
                target = matches[0]
                session = self.client.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
                return target, session
            time.sleep(0.05)
        raise TimeoutError("Native managed open did not create its tab")

    def wait_document(self, session, url):
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            try:
                state = self.client.evaluate("({ready:document.readyState==='complete',url:location.href})", session)
                if state == {"ready": True, "url": url}:
                    return
            except ProtocolError:
                pass
            time.sleep(0.05)
        raise TimeoutError("Native diagnostic document did not complete")

    def visible_window(self, target):
        window = self.client.call("Browser.getWindowForTarget", {"targetId": target})
        observed = self.core.window()
        if window["bounds"].get("windowState") == "minimized" or not observed["visible_count"]:
            raise RuntimeError("Owned native Chromium window was not visible")
        return {"devtools_window_id": window["windowId"], "native": observed}

    def sandbox_observation(self):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            rows = []
            processes = self.client.call("SystemInfo.getProcessInfo")["processInfo"]
            for process in processes:
                pid, role = process.get("id"), process.get("type")
                if type(pid) is not int or not 0 < pid <= 0xffffffff or not isinstance(role, str):
                    raise ProtocolError("Invalid native Core process description")
                row = self.core.inspect(pid)
                rows.append({"role": role, **row})
            sandboxed = [row for row in rows if row["role"].lower() in {"renderer", "gpu"}]
            roles = {row["role"].lower() for row in sandboxed}
            if {"renderer", "gpu"} <= roles and all(row["active"] and not row["elevated"] and
                    (row["restricted"] or row["app_container"]) and row["integrity"] <= 0x2000 for row in sandboxed):
                return rows
            time.sleep(0.05)
        raise RuntimeError("Native renderer/GPU sandbox tokens were not observed")

    def close(self):
        if self.closed:
            return
        self.closed = True
        try:
            try:
                self.send_control({"v": 1, "op": "close"})
            except (OSError, TimeoutError):
                self.report["control_close_failed"] = True
            finally:
                self.control.close()
            try:
                self.core.close()
            finally:
                self.report["cleanup"] = dict(self.core.report)
        finally:
            try:
                self.client.close()
            finally:
                try:
                    self.broker.close()
                finally:
                    self.report["broker"] = dict(self.broker.report)
                    self.report["production_cm_netstack_used"] = self.broker.report.get("production_cm_netstack_used") is True

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
