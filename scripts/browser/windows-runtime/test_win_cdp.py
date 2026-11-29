from collections import deque
import json
import unittest
from unittest.mock import patch

from win_cdp import MAX_MESSAGE, PipeClient, ProtocolError


class Endpoint:
    def __init__(self, messages=()):
        self.messages = deque(messages)
        self.written = bytearray()
        self.closed = False

    def read_some(self, limit, timeout):
        if timeout <= 0 or not self.messages:
            raise TimeoutError("Owned fixture exhausted")
        data = self.messages.popleft()
        if len(data) > limit:
            self.messages.appendleft(data[limit:])
            data = data[:limit]
        return data

    def write_all(self, data, timeout):
        if timeout <= 0:
            raise TimeoutError("Owned fixture deadline")
        self.written.extend(data)

    def close(self):
        self.closed = True


def frame(value):
    return json.dumps(value).encode() + b"\0"


class WindowsDevToolsTests(unittest.TestCase):
    def test_fragmented_reply_events_and_matching_session(self):
        event = frame({"method": "Network.responseReceived", "params": {}})
        reply = frame({"id": 1, "sessionId": "own", "result": {"answer": 42}})
        receive, send = Endpoint([event, reply[:7], reply[7:]]), Endpoint()
        client = PipeClient(receive, send)
        seen = []
        client.event_handler = seen.append
        self.assertEqual(client.call("Runtime.evaluate", session="own"), {"answer": 42})
        self.assertEqual(json.loads(send.written.rstrip(b"\0"))["sessionId"], "own")
        self.assertEqual(len(seen), 1)
        client.close()
        self.assertTrue(receive.closed and send.closed)

    def test_wrong_session_and_private_upstream_errors_are_not_exposed(self):
        for response in ({"id": 1, "sessionId": "foreign", "result": {}},
                         {"id": 1, "error": {"message": "private-token-query"}}):
            client = PipeClient(Endpoint([frame(response)]), Endpoint())
            with self.assertRaises(ProtocolError) as error:
                client.call("Browser.getVersion")
            self.assertNotIn("private-token", str(error.exception))

    def test_bounds_incoming_and_outgoing_messages(self):
        client = PipeClient(Endpoint([b"x" * (MAX_MESSAGE + 1)]), Endpoint())
        with self.assertRaises(ProtocolError):
            client.call("Browser.getVersion")
        with self.assertRaises(ProtocolError):
            PipeClient(Endpoint(), Endpoint()).call("Runtime.evaluate", {"expression": "x" * MAX_MESSAGE})

    def test_event_flood_cannot_extend_absolute_deadline(self):
        client = PipeClient(Endpoint([frame({"method": "event"})] * 10), Endpoint())
        with patch("win_cdp.time.monotonic", side_effect=[0, 0, 0, 0.001, 1]):
            with self.assertRaises(TimeoutError):
                client.call("Browser.getVersion", timeout=0.1)


if __name__ == "__main__":
    unittest.main()
