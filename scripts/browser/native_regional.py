#!/usr/bin/env python3
"""Verify account regions with a signed diagnostic Core and fresh private profiles.

Four accounts each reopen twice, then a ninth round checks actual proxy GeoIP.
Only example.com, one header echo service, and existing default GeoIP endpoints
are allowed. ServiceWorker source is one exact CDP-fulfilled test script; ordinary
HTTPS and echo certificate verification remain unchanged. --self-test is offline.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import socketserver
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock
from urllib.parse import urlsplit

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "gate"))
from native_interactive import build_binary, private_read, private_write, test_binary
from native_regional_proxy import ECHO_HOSTS, RegionalProxy
from controlled_proxy import receive
from native_interactive_proxy import dns_error, question_fields

OWNER = "claude-manager/native-regional-v1"
TEST = "browser::native::regional_test::native_account_regional"


def create_output(path):
    if path.name in {"", ".", ".."}:
        raise ValueError("A new named output directory is required")
    path = path.parent.resolve(strict=True) / path.name
    if path.exists() or path.is_symlink():
        raise ValueError("Regional evidence must use a new private directory")
    path.mkdir(mode=0o700)
    private_write(path / ".cm-native-regional.json", {"owner": OWNER})
    return path


class Control:
    def __init__(self, output, proxy):
        self.path = output / "control.sock"
        if len(os.fsencode(self.path)) > 100 or self.path.exists() or self.path.is_symlink():
            raise ValueError("A short new private control socket is required")

        class Handler(socketserver.BaseRequestHandler):
            def handle(self):
                self.request.settimeout(2)
                try:
                    length = struct.unpack(">I", receive(self.request, 4))[0]
                    if not 1 <= length <= 128:
                        return
                    request = json.loads(receive(self.request, length))
                    if (type(request) is not dict or set(request) != {"version", "op"}
                            or type(request["version"]) is not int or request != {"version": 1, "op": "snapshot"}):
                        return
                    data = json.dumps({"version": 1, "ok": True, "result": proxy.snapshot()}).encode()
                    if len(data) > 16384:
                        return
                    self.request.sendall(struct.pack(">I", len(data)) + data)
                except (OSError, ValueError):
                    return

        self.server = socketserver.UnixStreamServer(str(self.path), Handler)
        os.chmod(self.path, 0o600)
        self.thread = threading.Thread(target=self.server.serve_forever,
            kwargs={"poll_interval": 0.05}, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.thread.join(timeout=3)
        self.server.server_close()


def sources():
    files = [Path(__file__).resolve(), HERE / "native_regional_proxy.py",
             HERE / "native_interactive_proxy.py", HERE / "gate/controlled_proxy.py",
             HERE / "gate/doh_fixture.py"]
    native = ROOT / "crates/cm-daemon/src/browser/native"
    files += [native / name for name in ("regional_test.rs", "regional_protocol.rs", "regional_checks.rs", "regional_page.rs")]
    return {str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest() for path in files}


def cancel(output):
    private_write(output / "regional-cancel.json", {"owner": OWNER})


def run(arguments):
    if sys.platform != "darwin" or not 300 <= arguments.timeout <= 1200:
        raise ValueError("Regional runtime requires macOS and a 300 to 1200 second bound")
    if arguments.echo not in {f"https://{host}/headers" for host in ECHO_HOSTS}:
        raise ValueError("Only the fixed HTTPS header echo endpoints are accepted")
    os.umask(0o077)
    output = create_output(arguments.output)
    environment = dict(os.environ, CARGO_INCREMENTAL="0", CARGO_TARGET_DIR=str(ROOT / "target"))
    binary = test_binary(arguments.test_binary) if arguments.test_binary else build_binary(output, environment)
    private_write(output / "fixture-sources.json", sources())
    report = {"execution_completed": False, "regional_checks_passed": False,
              "cleanup_confirmed": False, "real_proxy_geoip_to_website_verified": False,
              "full_packet_containment_verified": False, "forced_test_host_stop": False}
    with RegionalProxy(arguments.timeout + 180, urlsplit(arguments.echo).hostname) as proxy:
        with Control(output, proxy) as control:
            configuration = output / "private-config.json"
            private_write(configuration, {"version": 1,
                "bundle": str(arguments.bundle.resolve(strict=True)),
                "launcher": str(arguments.launcher.resolve(strict=True)), "output": str(output),
                "control": str(control.path), "echo_url": arguments.echo,
                "proxy_port": proxy.port, "username": proxy.username.decode(),
                "password": proxy.password.decode(), "timeout_seconds": arguments.timeout})
            environment["BROWSER_NATIVE_REGIONAL_CONFIG"] = str(configuration)
            with (output / "regional.log").open("xb") as log:
                process = subprocess.Popen([str(binary), TEST, "--ignored", "--exact", "--nocapture"],
                    cwd=ROOT, env=environment, stdin=subprocess.DEVNULL, stdout=log,
                    stderr=subprocess.STDOUT, start_new_session=True)
                print(json.dumps({"output": str(output), "test_pid": process.pid}), flush=True)
                try:
                    process.wait(timeout=arguments.timeout + 30)
                except (subprocess.TimeoutExpired, KeyboardInterrupt):
                    cancel(output)
                    try:
                        process.wait(timeout=150)
                    except (subprocess.TimeoutExpired, KeyboardInterrupt):
                        report["forced_test_host_stop"] = True
                        process.terminate()
                        try:
                            process.wait(timeout=10)
                        except subprocess.TimeoutExpired:
                            process.kill()
                            process.wait()
                report["returncode"] = process.returncode
                report["execution_completed"] = process.returncode == 0
            try:
                result = private_read(output / "regional-result.json", limit=1024 * 1024)
                rounds = result.get("result", {}).get("rounds", [])
                report["regional_checks_passed"] = (result.get("passed") is True and len(rounds) == 9
                    and all(row.get("passed") is True for row in rounds))
                report["cleanup_confirmed"] = (len(rounds) == 9
                    and all(row.get("cleanup", {}).get("confirmed") is True for row in rounds))
                report["real_proxy_geoip_to_website_verified"] = (result.get("result", {})
                    .get("real_proxy_geoip_to_website_verified") is True)
            except (OSError, ValueError):
                pass
    report["proxy"] = proxy.snapshot()
    private_write(output / "result.json", report)
    passed = all(report[name] for name in ("execution_completed", "regional_checks_passed",
        "cleanup_confirmed", "real_proxy_geoip_to_website_verified")) and not report["forced_test_host_stop"]
    if not passed:
        raise RuntimeError("Regional verification is incomplete; inspect its private evidence")


class Buffer:
    def __init__(self, data):
        self.data, self.sent = data, b""

    def recv(self, count):
        value, self.data = self.data[:count], self.data[count:]
        return value

    def sendall(self, data):
        self.sent += data

    def settimeout(self, _):
        pass


class OfflineTests(unittest.TestCase):
    def test_output_is_private_new_and_rejects_links(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = create_output(Path(temporary) / "fixture")
            self.assertEqual(stat.S_IMODE(output.stat().st_mode), 0o700)
            self.assertEqual(private_read(output / ".cm-native-regional.json"), {"owner": OWNER})
            with self.assertRaises(ValueError):
                create_output(output)
            (output / "regional-cancel.json").symlink_to(output / ".cm-native-regional.json")
            with self.assertRaises(OSError):
                cancel(output)

    def test_domain_proxy_passes_only_allowlisted_names_to_verified_dns(self):
        proxy = RegionalProxy(60, "httpbingo.org")
        try:
            with mock.patch("native_regional_proxy.exchange", return_value=(b"response", {"93.184.216.34"})) as call:
                self.assertEqual(proxy._resolve("ipwho.is"), {"93.184.216.34"})
                self.assertEqual(question_fields(call.call_args.args[0])[2], "ipwho.is")
                for host in ("claude.ai", "api.anthropic.com", "localhost", "not-ipwho.is"):
                    with self.assertRaises(ValueError):
                        proxy._resolve(host)
                self.assertEqual(call.call_count, 1)
            self.assertEqual(proxy.snapshot()["dns_hosts"], {"ipwho.is": 1})
        finally:
            proxy.server.server_close()

    def test_auth_and_ipv4_or_domain_destination_rejections(self):
        proxy = RegionalProxy(60, "httpbingo.org")
        try:
            bad = Buffer(b"\5\1\2\1\1x\1x")
            proxy._serve(bad)
            self.assertEqual(bad.sent, b"\5\2\1\1")
            prefix = b"\5\1\2\1" + bytes([len(proxy.username)]) + proxy.username
            prefix += bytes([len(proxy.password)]) + proxy.password + b"\5\1\0"
            for destination in (b"\1" + socket.inet_aton("127.0.0.1"), b"\3\11claude.ai"):
                stream = Buffer(prefix + destination + struct.pack(">H", 443))
                proxy._serve(stream)
                self.assertEqual(stream.sent[-10:], b"\5\2\0\1" + b"\0" * 6)
            self.assertEqual(proxy.snapshot()["domain_requests"], {})
        finally:
            proxy.server.server_close()

    def test_dns_pipeline_refuses_other_hosts_without_closing_allowed_question(self):
        proxy = RegionalProxy(60, "httpbingo.org")
        def query(host):
            labels = b"".join(bytes([len(part)]) + part.encode() for part in host.split("."))
            return struct.pack(">6H", 7, 0x100, 1, 0, 0, 0) + labels + b"\0\0\1\0\1"
        wrong, allowed = query("claude.ai"), query("example.com")
        stream = Buffer(b"".join(struct.pack(">H", len(value)) + value for value in (wrong, allowed)))
        try:
            with mock.patch("native_regional_proxy.exchange", return_value=(dns_error(allowed, 2), set())) as call:
                proxy._serve_dns(stream)
            call.assert_called_once_with(allowed)
            self.assertEqual(proxy.snapshot()["dns_queries"], 2)
            self.assertEqual(proxy.snapshot()["refused_dns"], 1)
            self.assertEqual(struct.unpack_from(">H", stream.sent, 4)[0] & 15, 5)
        finally:
            proxy.server.server_close()

    def test_authenticated_domain_connect_relays_through_verified_public_address(self):
        proxy = RegionalProxy(60, "httpbingo.org")
        upstream = mock.Mock()
        try:
            payload = b"synthetic TLS bytes"
            prefix = b"\5\1\2\1" + bytes([len(proxy.username)]) + proxy.username
            prefix += bytes([len(proxy.password)]) + proxy.password
            stream = Buffer(prefix + b"\5\1\0\3\10ipwho.is" + struct.pack(">H", 443) + payload)
            with mock.patch.object(proxy, "_resolve", return_value={"93.184.216.34"}) as resolve, \
                    mock.patch("native_regional_proxy.socket.socket", return_value=upstream), \
                    mock.patch("native_regional_proxy.select.select", return_value=([stream], [], [])):
                proxy._serve(stream)
            resolve.assert_called_once_with("ipwho.is")
            upstream.connect.assert_called_once_with(("93.184.216.34", 443))
            upstream.sendall.assert_called_once_with(payload)
            upstream.close.assert_called_once()
            self.assertEqual(proxy.snapshot()["domain_connections"], {"ipwho.is": 1})
            self.assertEqual(proxy.snapshot()["bytes_to_upstream"], len(payload))
            self.assertEqual(stream.sent[-10:], b"\5\0\0\1" + b"\0" * 6)
        finally:
            proxy.server.server_close()

    def test_control_socket_is_private_bounded_and_returns_only_snapshot(self):
        proxy = RegionalProxy(60, "httpbingo.org")
        try:
            with tempfile.TemporaryDirectory(prefix="nr-", dir="/tmp") as directory:
                with Control(Path(directory), proxy) as control:
                    self.assertEqual(stat.S_IMODE(control.path.stat().st_mode), 0o600)
                    with socket.socket(socket.AF_UNIX) as client:
                        client.settimeout(2)
                        client.connect(str(control.path))
                        request = b'{"version":1,"op":"snapshot"}'
                        client.sendall(struct.pack(">I", len(request)) + request)
                        data = json.loads(receive(client, struct.unpack(">I", receive(client, 4))[0]))
                    self.assertTrue(data["ok"])
                    self.assertNotIn(proxy.username.decode(), json.dumps(data))
                    self.assertNotIn(proxy.password.decode(), json.dumps(data))
        finally:
            proxy.server.server_close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--test-binary", type=Path)
    parser.add_argument("--timeout", type=int, default=1200)
    parser.add_argument("--echo", choices=sorted(f"https://{host}/headers" for host in ECHO_HOSTS),
                        default="https://httpbingo.org/headers")
    run(parser.parse_args())


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]]) if sys.argv[1:] == ["--self-test"] else main()
