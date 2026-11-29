#!/usr/bin/env python3
"""Open a production Core in a new private fixture for at most twenty minutes.

The initial page is example.com. Replace control.json atomically with
{"id":1,"op":"reopen"}, {"id":2,"op":"open","url":"https://example.org/"},
or {"id":3,"op":"finish"}.
IDs must increase. state.json reports session readiness, not page/login success.
Run --self-test for offline checks; it never starts Cargo or a browser.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import socket
import stat
import subprocess
import sys
import tempfile
import time
import unittest
import struct
from unittest import mock

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "gate"))
from native_interactive_proxy import InteractiveProxy, dns_addresses, dns_error, dns_question

OWNER = "claude-manager/native-interactive-v1"
TEST = "browser::native::interactive_test::native_production_interactive"


def private_read(path, limit=16384):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as source:
        info = os.fstat(source.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid()
                or info.st_mode & 0o077 or info.st_size > limit):
            raise ValueError("A bounded private regular file is required")
        data = source.read(limit + 1)
    if len(data) > limit:
        raise ValueError("Private file exceeded its size limit")
    return json.loads(data)


def private_write(path, value):
    if path.exists() or path.is_symlink():
        private_read(path)
    descriptor, name = tempfile.mkstemp(prefix=".interactive-", dir=path.parent)
    with os.fdopen(descriptor, "w") as output:
        json.dump(value, output, indent=2)
        output.flush()
        os.fsync(output.fileno())
    os.replace(name, path)


def create_output(path):
    path = path.parent.resolve(strict=True) / path.name
    if path.exists() or path.is_symlink() or path.name in {"", ".", ".."}:
        raise ValueError("A new dedicated output directory is required")
    path.mkdir(mode=0o700)
    private_write(path / ".cm-native-interactive.json", {"owner": OWNER})
    return path


def test_binary(path):
    path = path.absolute()
    info = path.lstat()
    directory = (ROOT / "target/debug/deps").resolve(strict=True)
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid() or not info.st_mode & 0o100
            or path.parent.resolve(strict=True) != directory
            or not re.fullmatch(r"cm_daemon-[0-9a-f]{16}", path.name)):
        raise ValueError("Expected the repository's compiled daemon unit-test binary")
    return path.resolve(strict=True)


def build_binary(output, environment):
    log = output / "cargo-artifacts.jsonl"
    with log.open("xb") as stream:
        result = subprocess.run(["cargo", "test", "-p", "cm-daemon", "--lib", "--no-run",
                                 "--message-format=json"], cwd=ROOT, env=environment,
                                stdin=subprocess.DEVNULL, stdout=stream, stderr=stream, timeout=180)
    if result.returncode or log.stat().st_size > 16 * 1024 * 1024:
        raise RuntimeError("The dedicated interactive test could not be compiled; inspect its private log")
    binaries = set()
    for line in log.read_text().splitlines():
        try:
            item = json.loads(line)
        except ValueError:
            continue
        if (item.get("reason") == "compiler-artifact" and item.get("target", {}).get("name") == "cm_daemon"
                and item.get("profile", {}).get("test") and item.get("executable")):
            binaries.add(test_binary(Path(item["executable"])))
    if len(binaries) != 1:
        raise ValueError("Cargo did not identify exactly one daemon test executable")
    return binaries.pop()


def request_finish(output):
    identifier = 0
    for name, key in (("state.json", "last_command_id"), ("control.json", "id")):
        try:
            value = private_read(output / name).get(key, 0)
        except FileNotFoundError:
            continue
        if not isinstance(value, int) or isinstance(value, bool) or not 0 <= value < 2**64 - 1:
            raise ValueError("Invalid command identifier")
        identifier = max(identifier, value)
    private_write(output / "control.json", {"id": identifier + 1, "op": "finish"})


def clean_profile_shutdown(output, state):
    profile = Path(state["profile"])
    if (profile.name != "browser" or profile.parent.parent != output
            or not re.fullmatch(r"[0-9a-f-]{36}", profile.parent.name)):
        raise ValueError("Profile must belong to the dedicated interactive account")
    preferences = private_read(profile / "Default/Preferences", limit=4 * 1024 * 1024)
    return preferences.get("profile", {}).get("exit_type") == "Normal"


def run(arguments):
    if sys.platform != "darwin" or not 60 <= arguments.timeout <= 1200:
        raise ValueError("A macOS interactive session of 60 to 1200 seconds is required")
    os.umask(0o077)
    output = create_output(arguments.output)
    environment = os.environ.copy()
    environment.update(CARGO_INCREMENTAL="0", CARGO_TARGET_DIR=str(ROOT / "target"))
    binary = test_binary(arguments.test_binary) if arguments.test_binary else build_binary(output, environment)
    report = {"execution_completed": False, "cleanup_confirmed": False, "clean_shutdown_verified": False,
              "page_login_history_require_manual_verification": True, "global_packet_evidence": False}
    with InteractiveProxy(arguments.timeout + 45) as proxy:
        configuration = output / "private-config.json"
        private_write(configuration, {"version": 1, "bundle": str(arguments.bundle.resolve(strict=True)),
            "launcher": str(arguments.launcher.resolve(strict=True)), "output": str(output),
            "proxy_port": proxy.port, "username": proxy.username.decode(),
            "password": proxy.password.decode(), "timeout_seconds": arguments.timeout,
            "locale": arguments.locale, "timezone": arguments.timezone})
        environment["BROWSER_NATIVE_INTERACTIVE_CONFIG"] = str(configuration)
        with (output / "interactive.log").open("xb") as log:
            process = subprocess.Popen([str(binary), TEST, "--ignored", "--exact", "--nocapture"],
                cwd=ROOT, env=environment, stdin=subprocess.DEVNULL, stdout=log,
                stderr=subprocess.STDOUT, start_new_session=True)
            print(json.dumps({"output": str(output), "state": str(output / "state.json"),
                "control": str(output / "control.json"), "test_pid": process.pid}), flush=True)
            try:
                process.wait(timeout=arguments.timeout + 15)
            except (subprocess.TimeoutExpired, KeyboardInterrupt):
                try:
                    request_finish(output)
                    process.wait(timeout=30)
                except (OSError, ValueError, subprocess.TimeoutExpired, KeyboardInterrupt):
                    process.terminate()
                    try:
                        process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()
            report["test_returncode"] = process.returncode
            report["execution_completed"] = process.returncode == 0
        try:
            state = private_read(output / "state.json")
            report["cleanup_confirmed"] = (process.returncode == 0
                and state.get("status") in {"finished", "timed_out"} and state.get("browser_alive") is False)
            report["clean_shutdown_verified"] = report["cleanup_confirmed"] and clean_profile_shutdown(output, state)
        except (OSError, ValueError):
            pass
    report["proxy"] = proxy.report
    private_write(output / "interactive-result.json", report)
    if not all(report[name] for name in ("execution_completed", "cleanup_confirmed", "clean_shutdown_verified")):
        raise RuntimeError("Interactive run did not complete cleanly; private evidence was retained")


class OfflineTests(unittest.TestCase):
    @staticmethod
    def query():
        return struct.pack(">6H", 7, 0x100, 1, 0, 0, 0) + b"\x06claude\x02ai\x00\x00\x01\x00\x01"

    def test_public_dns_requires_exact_question_and_public_addresses(self):
        query = self.query()
        response = struct.pack(">6H", 7, 0x8180, 1, 1, 0, 0) + query[12:]
        record = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 60, 4)
        self.assertEqual(dns_addresses(query, response + record + socket.inet_aton("93.184.216.34")), {"93.184.216.34"})
        for address in ("127.0.0.1", "10.0.0.1", "192.0.2.1", "169.254.169.254", "224.0.0.1"):
            with self.assertRaises(ValueError):
                dns_addresses(query, response + record + socket.inet_aton(address))
        with self.assertRaises(ValueError):
            dns_addresses(query, response + record + socket.inet_aton("93.184.216.34") + b"x")

    def test_dns_rejects_non_a_and_multiple_questions(self):
        for packet in (self.query()[:-4] + b"\x00\x1c\x00\x01", self.query()[:4] + b"\x00\x02" + self.query()[6:]):
            with self.assertRaises(ValueError):
                dns_question(packet)

    def test_dns_pipeline_refuses_unsupported_question_and_keeps_the_next_one(self):
        class Stream:
            def __init__(self, data):
                self.data, self.sent = data, b""
            def recv(self, size):
                value, self.data = self.data[:size], self.data[size:]
                return value
            def sendall(self, value):
                self.sent += value
            def settimeout(self, _):
                pass
        query = self.query()
        unsupported = query[:-4] + b"\x00\x1c\x00\x01"
        stream = Stream(b"".join(struct.pack(">H", len(value)) + value for value in (unsupported, query)))
        proxy = InteractiveProxy(60)
        try:
            with mock.patch("native_interactive_proxy.exchange", return_value=(dns_error(query, 2), set())) as exchange_call:
                proxy._serve_dns(stream)
            exchange_call.assert_called_once_with(query)
            first = struct.unpack(">H", stream.sent[:2])[0]
            second = 2 + first
            self.assertEqual(struct.unpack_from(">H", stream.sent, 4)[0] & 15, 5)
            self.assertEqual(struct.unpack_from(">H", stream.sent, second + 4)[0] & 15, 2)
            self.assertEqual(proxy.report["dns_queries"], 2)
        finally:
            proxy.server.server_close()

    def test_private_output_and_links(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = create_output(Path(temporary) / "fixture")
            self.assertEqual(output.stat().st_mode & 0o777, 0o700)
            with self.assertRaises(ValueError):
                create_output(output)
            path = output / "control.json"
            path.symlink_to(output / ".cm-native-interactive.json")
            with self.assertRaises(OSError):
                private_write(path, {"id": 1, "op": "finish"})

    def test_finish_advances_existing_identifier(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = create_output(Path(temporary) / "fixture")
            private_write(output / "state.json", {"last_command_id": 3})
            private_write(output / "control.json", {"id": 7, "op": "reopen"})
            request_finish(output)
            self.assertEqual(private_read(output / "control.json"), {"id": 8, "op": "finish"})

    def test_clean_shutdown_requires_the_private_account_preferences(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            profile = output / "00000000-0000-4000-8000-000000000001/browser"
            (profile / "Default").mkdir(parents=True, mode=0o700)
            state = {"profile": str(profile)}
            for value, expected in (("Normal", True), ("Crashed", False)):
                private_write(profile / "Default/Preferences", {"profile": {"exit_type": value}})
                self.assertEqual(clean_profile_shutdown(output, state), expected)
            with self.assertRaises(ValueError):
                clean_profile_shutdown(output / "other", state)

    def test_proxy_rejects_bad_auth_and_unlearned_destinations(self):
        class Stream:
            def __init__(self, data):
                self.data, self.sent = data, b""
            def recv(self, size):
                data, self.data = self.data[:size], self.data[size:]
                return data
            def sendall(self, data):
                self.sent += data
            def settimeout(self, _):
                pass
        proxy = InteractiveProxy(60)
        try:
            stream = Stream(b"\x05\x01\x02\x01\x01x\x01x")
            proxy._serve(stream)
            self.assertEqual(stream.sent, b"\x05\x02\x01\x01")
            credentials = b"\x01" + bytes([len(proxy.username)]) + proxy.username + bytes([len(proxy.password)]) + proxy.password
            for address, port in (("93.184.216.34", 443), ("127.0.0.1", 80)):
                stream = Stream(b"\x05\x01\x02" + credentials + b"\x05\x01\x00\x01"
                                + socket.inet_aton(address) + struct.pack(">H", port))
                proxy._serve(stream)
                self.assertEqual(stream.sent[-10:], b"\x05\x02\x00\x01" + b"\x00" * 6)
        finally:
            proxy.server.server_close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--test-binary", type=Path, help="Reuse this repository's already compiled test executable")
    parser.add_argument("--timeout", type=int, default=1200)
    parser.add_argument("--locale", default="en_US.UTF-8", help="Saved account locale for the private fixture")
    parser.add_argument("--timezone", default="UTC", help="Saved account time zone for the private fixture")
    run(parser.parse_args())


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]]) if sys.argv[1:] == ["--self-test"] else main()
