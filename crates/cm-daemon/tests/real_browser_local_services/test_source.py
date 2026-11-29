"""Pure fixture/parser checks; does not start a VM, browser, listener, or MCP process."""
import ast
import hashlib
import io
import json
import pathlib
import queue
import subprocess
import sys
import tarfile
import tempfile
import threading
import types
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parent


def controller_source():
    source = (ROOT / "controller.py").read_text()
    for key, name in [("__CM_FIXTURE_SERVER__", "server.py"),
                      ("__CM_FIXTURE_PINS__", "dependency-pins.json"),
                      ("__CM_FIXTURE_HMR_HELPER__", "hmr.py"),
                      ("__CM_FIXTURE_HMR_SERVER__", "hmr_server.mjs")]:
        source = source.replace(key, json.dumps((ROOT / name).read_text()))
    if "__CM_FIXTURE_" in source:
        raise ValueError("unexpanded source placeholder")
    return source


def definitions():
    namespace = {"__name__": "owned_fixture_source_test"}
    exec(compile(controller_source(), "fixture-controller", "exec"), namespace)
    return namespace


class SourceTests(unittest.TestCase):
    def test_every_python_source_and_embedded_controller_compiles_without_running(self):
        for name in ["server.py", "hmr.py", "controller.py"]:
            ast.parse((ROOT / name).read_text(), filename=name)
        ast.parse(controller_source(), filename="expanded-controller")

    def test_dependency_pins_match_exact_workspace_lock_integrities(self):
        pins = json.loads((ROOT / "dependency-pins.json").read_text())
        lock = ROOT.parents[3] / "apps/desktop/pnpm-lock.yaml"
        content = lock.read_bytes()
        self.assertEqual(hashlib.sha256(content).hexdigest(), pins["workspaceLockSha256"])
        self.assertEqual(pins["nodeVersion"], "22.23.4")
        self.assertEqual(len(pins["packages"]), 15)
        for package in pins["packages"]:
            key = package["name"] + "@" + package["version"]
            self.assertIn(key, content.decode())
            self.assertIn(package["integrity"], content.decode())

    def test_archive_paths_reject_traversal_absolute_windows_and_ambiguous_components(self):
        safe = definitions()["hmr_namespace"]["safe_name"]
        for name in ["../outside", "/outside", "a/../outside", "./node", "a\\b", "a\x00b", "", "x" * 513]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                safe(name)
        self.assertEqual(str(safe("node_modules/@rolldown/binding-linux-arm64-gnu/package.json")),
                         "node_modules/@rolldown/binding-linux-arm64-gnu/package.json")

    def test_archive_symlink_and_duplicate_members_fail_before_any_node_execution(self):
        receive = definitions()["hmr_namespace"]["receive"]
        for kind in ["symlink", "duplicate"]:
            archive = io.BytesIO()
            with tarfile.open(fileobj=archive, mode="w:gz") as output:
                entry = tarfile.TarInfo("node")
                if kind == "symlink":
                    entry.type = tarfile.SYMTYPE
                    entry.linkname = "/bin/sh"
                    output.addfile(entry)
                else:
                    output.addfile(entry, io.BytesIO())
                    output.addfile(entry, io.BytesIO())
            content = archive.getvalue()
            with tempfile.TemporaryDirectory() as directory, patch.object(sys, "stdin", types.SimpleNamespace(buffer=io.BytesIO(content))), patch.object(subprocess, "run") as spawn:
                with self.assertRaises((ValueError, FileExistsError)):
                    receive(directory, len(content), hashlib.sha256(content).hexdigest())
                spawn.assert_not_called()

    def test_archive_truncation_checksum_and_size_fail_before_extraction(self):
        receive = definitions()["hmr_namespace"]["receive"]
        for data, size, digest in [(b"abc", 4, "0" * 64), (b"abc", 3, "0" * 64),
                                   (b"", True, "0" * 64), (b"", 257 * 1024 * 1024, "0" * 64)]:
            with tempfile.TemporaryDirectory() as directory, patch.object(sys, "stdin", types.SimpleNamespace(buffer=io.BytesIO(data))), patch.object(subprocess, "run") as spawn:
                with self.assertRaises(ValueError):
                    receive(directory, size, digest)
                spawn.assert_not_called()

    def test_mcp_replies_require_exact_numeric_id_and_reject_eof_or_foreign_ids(self):
        bridge_type = definitions()["Bridge"]
        for value in [None, {"jsonrpc": "2.0", "id": True, "result": {}},
                      {"jsonrpc": "2.0", "id": 2, "result": {}}, {"invalid": True}]:
            bridge = object.__new__(bridge_type)
            bridge.sequence = 0
            bridge.process = types.SimpleNamespace(stdin=io.BytesIO())
            bridge.messages = queue.Queue()
            bridge.messages.put(value)
            with self.assertRaises(ValueError):
                bridge.request({"jsonrpc": "2.0", "method": "tools/list"})
        bridge = object.__new__(bridge_type)
        bridge.sequence = 0
        bridge.process = types.SimpleNamespace(stdin=io.BytesIO())
        bridge.messages = queue.Queue()
        expected = {"jsonrpc": "2.0", "id": 1, "result": {"tools": []}}
        bridge.messages.put(expected)
        self.assertEqual(bridge.request({"jsonrpc": "2.0", "method": "tools/list"}), expected)

    def test_controller_rejects_duplicate_json_keys(self):
        parse = definitions()["unique_object"]
        with self.assertRaises(ValueError):
            json.loads('{"id":1,"id":2}', object_pairs_hook=parse)

    def test_expected_revoke_socket_errors_are_recorded_but_unexpected_server_failures_remain_fatal(self):
        server_type = definitions()["FixtureServer"]
        server = object.__new__(server_type)
        server.guard = threading.Lock()
        server.errors = {}
        server.fatal = None
        try:
            raise BrokenPipeError("own socket was revoked")
        except BrokenPipeError:
            server.handle_error(None, None)
        self.assertEqual(server.errors, {"BrokenPipeError": 1})
        self.assertIsNone(server.fatal)
        try:
            raise ValueError("unexpected fixture protocol error")
        except ValueError:
            server.handle_error(None, None)
        self.assertEqual(server.fatal, "ValueError")


if __name__ == "__main__":
    unittest.main()
