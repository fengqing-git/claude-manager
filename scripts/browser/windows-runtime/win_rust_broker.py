"""Connect one private Core pipe to a physically copied Rust CLI in its own Job."""

from __future__ import annotations

from pathlib import Path, PureWindowsPath
import re
import subprocess
import uuid

from core_manifest import ordinary, read_json, regular_digest

NAMES = frozenset({"win-rust-launch.exe", "cm-browser-gate-harness.exe"})


def managed_root(value):
    path = PureWindowsPath(value)
    if not re.fullmatch(r"D:\\cm-browser-runtime-gate\\[0-9a-f]{32}", str(path)):
        raise ValueError("An exact managed Windows runtime root is required")
    return path


def configuration(account, proxy):
    if not isinstance(account, str) or not re.fullmatch(r"[0-9a-f]{32}", account):
        raise ValueError("A dedicated canonical account identity is required")
    if type(proxy.port) is not int or not 0 < proxy.port <= 65535:
        raise ValueError("A bounded controlled proxy port is required")
    credentials = []
    for value in (proxy.username, proxy.password):
        if not isinstance(value, bytes) or not 1 <= len(value) <= 255:
            raise ValueError("Bounded controlled proxy credentials are required")
        text = value.decode("ascii", errors="strict")
        if any(not 33 <= ord(character) <= 126 for character in text):
            raise ValueError("Printable controlled proxy credentials are required")
        credentials.append(text)
    return {"schema_version": 1, "account_id": account,
            "proxy": {"address": "127.0.0.1:" + str(proxy.port),
                      "username": credentials[0], "password": credentials[1]}, "dns_resolvers": ["8.8.8.8"]}


def capture(root):
    managed_root(root)
    ordinary(root, root)
    directory = root / "broker"
    ordinary(directory, root)
    metadata = directory / "broker-stage.json"
    ordinary(metadata, root)
    manifest, checksum = read_json(metadata, bound=65536)
    if (not isinstance(manifest, dict) or manifest.get("kind") != "physical_windows_gate_rust_stage_v1" or
            manifest.get("run_id") != root.name or manifest.get("platform") != "windows-x64" or
            manifest.get("source_acl_modified") is not False or
            not isinstance(manifest.get("source_payload_sha256"), str) or
            not re.fullmatch(r"[0-9a-f]{64}", manifest["source_payload_sha256"])):
        raise ValueError("A physically staged and source-bound Rust CLI is required")
    files = manifest.get("files")
    if not isinstance(files, list) or len(files) != 2:
        raise ValueError("Exactly the Rust CLI and its private launcher must be staged")
    rows = {}
    for row in files:
        if (not isinstance(row, dict) or set(row) != {"path", "bytes", "sha256", "source_file_id", "copy_file_id"} or
                not isinstance(row["path"], str) or row["path"] not in NAMES or row["path"] in rows or
                type(row["bytes"]) is not int or not 0 < row["bytes"] <= 64 * 1024**2 or
                not isinstance(row["sha256"], str) or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"]) or
                any(type(row[key]) is not int or not 0 < row[key] < 2**64
                    for key in ("source_file_id", "copy_file_id")) or row["source_file_id"] == row["copy_file_id"]):
            raise ValueError("Invalid copied Rust executable identity")
        path = directory / row["path"]
        ordinary(path, root)
        digest, _, info = regular_digest(path, row["bytes"], bound=64 * 1024**2)
        if digest != row["sha256"] or info.st_ino != row["copy_file_id"]:
            raise ValueError("Copied Rust executable bytes or identity changed")
        rows[row["path"]] = dict(row)
    if set(rows) != NAMES or {path.name for path in directory.iterdir()} != NAMES | {"broker-stage.json"}:
        raise ValueError("Unexpected member in the copied Rust runtime")
    if read_json(metadata, bound=65536)[1] != checksum:
        raise ValueError("Rust stage metadata changed while verifying its files")
    return {"stage_manifest_sha256": checksum, "source_payload_sha256": manifest["source_payload_sha256"],
            "files": rows}


def command(root, config, identity, settings):
    selected = managed_root(root)
    path = PureWindowsPath(config)
    if (path.name != "config.json" or path.parent.parent != selected / "state" or
            not re.fullmatch(r"rust-broker-[0-9a-f]{32}", path.parent.name)):
        raise ValueError("An exact newly owned private configuration path is required")
    binary = identity["files"]["cm-browser-gate-harness.exe"]
    return [str(selected / "broker/win-rust-launch.exe"), str(path), binary["sha256"],
            str(binary["bytes"]), str(binary["copy_file_id"]), settings["sha256"], str(settings["bytes"])]


class RustBroker:
    def __init__(self, root: Path, endpoint, account, proxy):
        managed_root(root)
        self.root, self.endpoint, self.proxy = root, endpoint, proxy
        self.settings = configuration(account, proxy)
        self.process, self.bridge, self.log, self.identity, self.config = None, None, None, None, None
        self.closed = False
        self.report = {"kind": "real_rust_cli_private_stdio", "production_cm_netstack_used": False,
                       "rust_cli_launched": False,
                       "production_netstack_lifecycle": False, "remote_account_proxy_used": False,
                       "exit_code": None, "forced_cleanup": False, "interrupted_for_test": False,
                       "binary_identity_unchanged": None, "configuration_unchanged": None,
                       "bridge": None, "owned_job_clean": False, "stopped": False}

    def __enter__(self):
        try:
            self.identity = capture(self.root)
            self.directory = self.root / "state" / ("rust-broker-" + uuid.uuid4().hex)
            self.directory.mkdir()
            ordinary(self.directory, self.root)
            self.config = self.directory / "config.json"
            from private_config import create
            from stdio_bridge import StdioBridge
            create(self.config, self.settings)
            self.settings = None
            digest, size, info = regular_digest(self.config, bound=16384)
            self.config_identity = {"sha256": digest, "bytes": size, "file_id": info.st_ino}
            self.log_path = self.directory / "stderr.log"
            self.log = self.log_path.open("xb")
            self.process = subprocess.Popen(command(self.root, self.config, self.identity, self.config_identity),
                                            cwd=self.root, bufsize=0, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            stderr=self.log, close_fds=True,
                                            creationflags=subprocess.CREATE_NEW_PROCESS_GROUP | 0x08000000)
            self.report["rust_cli_launched"] = True
            self.bridge = StdioBridge(self.endpoint, self.process).start()
            if capture(self.root) != self.identity:
                raise RuntimeError("Copied Rust runtime changed during launch")
            return self
        except BaseException:
            self.close()
            raise

    def set_enabled(self, enabled):
        if self.closed or self.process is None or self.process.poll() is not None:
            raise RuntimeError("The dedicated Rust broker is not active")
        self.proxy.set_enabled(enabled)

    def interrupt_for_test(self):
        if self.closed or self.process is None or self.process.poll() is not None:
            raise RuntimeError("The dedicated Rust broker is not active")
        self.report["interrupted_for_test"] = True
        self.process.terminate()
        self.process.wait(timeout=10)

    def close(self):
        if self.closed:
            return
        self.closed = True
        self.endpoint.close()
        errors = []
        try:
            if self.process is not None:
                try:
                    self.process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    self.report["forced_cleanup"] = True
                    self.process.kill()
                    self.process.wait(timeout=10)
                self.report["exit_code"] = self.process.returncode
            if self.bridge is not None:
                try:
                    self.bridge.close()
                except Exception as error:
                    errors.append(error)
                self.report["bridge"] = dict(self.bridge.report)
                self.report["production_cm_netstack_used"] = (
                    self.bridge.report["requests"] > 0 and self.bridge.report["responses"] > 0)
            if self.log is not None:
                self.log.close()
            if self.process is not None and self.log is not None:
                raw = self.log_path.read_bytes()
                marker = b"cm_gui_rust_owned_job primary_exit=0 remaining=0 forced=0\n"
                self.report["owned_job_clean"] = marker in raw.replace(b"\r\n", b"\n")
            if self.config is not None and hasattr(self, "config_identity"):
                digest, size, info = regular_digest(self.config, bound=16384)
                self.report["configuration_unchanged"] = self.config_identity == {
                    "sha256": digest, "bytes": size, "file_id": info.st_ino}
            if self.identity is not None:
                self.report["binary_identity_unchanged"] = capture(self.root) == self.identity
        finally:
            self.settings = None
            if self.process is not None:
                for stream in (self.process.stdin, self.process.stdout):
                    if stream is not None and not stream.closed:
                        stream.close()
            if self.log is not None:
                self.log.close()
            self.report["stopped"] = self.process is None or self.process.poll() is not None
        if errors:
            raise RuntimeError("The owned Rust relay did not drain") from errors[0]
        if any(self.report[key] is False for key in ("binary_identity_unchanged", "configuration_unchanged")):
            raise RuntimeError("The dedicated Rust runtime changed during execution")

    def __exit__(self, *_):
        self.close()
