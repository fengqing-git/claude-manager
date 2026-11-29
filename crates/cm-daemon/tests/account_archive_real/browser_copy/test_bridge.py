import importlib.util
import io
import pathlib
import queue
import subprocess
import unittest
from unittest.mock import Mock, mock_open, patch

spec = importlib.util.spec_from_file_location("archive_bridge", pathlib.Path(__file__).with_name("bridge.py"))
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)


class Child:
    stdin = io.BytesIO()


class BridgeTests(unittest.TestCase):
    def make(self, response):
        value = bridge.Bridge.__new__(bridge.Bridge)
        value.child = Child()
        value.child.stdin = io.BytesIO()
        value.messages = queue.Queue()
        value.messages.put(response)
        value.sequence = 0
        value.invalid = False
        return value

    def test_duplicate_fields_are_rejected(self):
        with self.assertRaises(ValueError):
            bridge.unique([("id", 1), ("id", 2)])

    def test_only_matching_integer_id_is_accepted(self):
        for response in ({"jsonrpc": "2.0", "id": True}, {"jsonrpc": "2.0", "id": 2}, None):
            with self.assertRaises(ValueError):
                self.make(response).request({"jsonrpc": "2.0", "method": "tools/list"})
        result = {"jsonrpc": "2.0", "id": 1, "result": {"tools": []}}
        self.assertEqual(self.make(result).request({"jsonrpc": "2.0", "method": "tools/list"}), result)

    def test_eof_and_invalid_frames_are_failures(self):
        value = self.make({"jsonrpc": "2.0", "id": 1, "result": {}})
        value.invalid = True
        with self.assertRaises(ValueError):
            value.request({"jsonrpc": "2.0", "method": "tools/list"})

    def test_mcp_failure_codes_distinguish_eof_invalid_frames_and_wrong_ids(self):
        cases = [(None, False, "mcp_ended"), ({}, True, "mcp_invalid_frame"),
                 ({"jsonrpc": "2.0", "id": 2}, False, "mcp_id_mismatch")]
        for response, invalid, expected in cases:
            value = self.make(response)
            value.invalid = invalid
            with self.assertRaises(bridge.BridgeFailure) as caught:
                value.request({"jsonrpc": "2.0", "method": "tools/list"})
            self.assertEqual(bridge.error_payload(caught.exception),
                             {"stage": "error", "code": expected})

    def test_timeout_and_cleanup_diagnostics_do_not_expose_exception_text(self):
        for error, expected in [(queue.Empty("private"), "mcp_response_timeout"),
                                (subprocess.TimeoutExpired(["private"], 15), "mcp_exit_timeout"),
                                (ValueError("private token"), "guest_input_invalid")]:
            self.assertEqual(bridge.error_payload(error), {"stage": "error", "code": expected})
        error = bridge.BridgeFailure("mcp_ended", "mcp_close_failed")
        self.assertEqual(bridge.error_payload(error),
                         {"stage": "error", "code": "mcp_ended", "cleanupCode": "mcp_close_failed"})

    def test_main_keeps_request_error_when_cleanup_also_fails(self):
        child = Mock()
        child.child.pid = 1
        child.request.side_effect = bridge.BridgeFailure("mcp_ended")
        child.close.side_effect = bridge.BridgeFailure("mcp_close_failed")
        commands = [{"nonce": "0" * 32}, {"op": "connect"},
                    {"op": "request", "message": {"method": "tools/list"}}]
        with patch.object(bridge, "read", side_effect=commands), \
                patch.object(bridge, "Bridge", return_value=child), \
                patch.object(bridge, "emit"), \
                patch("builtins.open", mock_open(read_data="owned-boot-id")):
            with self.assertRaises(bridge.BridgeFailure) as caught:
                bridge.main()
        self.assertEqual(bridge.error_payload(caught.exception),
                         {"stage": "error", "code": "mcp_ended", "cleanupCode": "mcp_close_failed"})
        child.close.assert_called_once()


if __name__ == "__main__":
    unittest.main()
