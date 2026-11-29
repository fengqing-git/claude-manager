import base64
from contextlib import contextmanager
import json
import socketserver
import struct
import threading
import time
import unittest
from unittest.mock import patch

import asyncio

from win_broker import DiagnosticBroker
from win_wire import validate


class MemoryEndpoint:
    def __init__(self):
        self.condition = threading.Condition()
        self.buffer = bytearray()
        self.closed = False
        self.peer_closed = False

    def read_exact(self, count, timeout=None):
        deadline = None if timeout is None else time.monotonic() + timeout
        with self.condition:
            while len(self.buffer) < count:
                if self.closed or self.peer_closed:
                    raise OSError("Owned fixture EOF")
                remaining = None if deadline is None else deadline - time.monotonic()
                if remaining is not None and remaining <= 0:
                    raise TimeoutError("Owned fixture timeout")
                self.condition.wait(remaining)
            result = bytes(self.buffer[:count])
            del self.buffer[:count]
            return result

    def write_all(self, data, timeout=5):
        with self.peer.condition:
            if self.peer.closed:
                raise OSError("Owned fixture is closed")
            self.peer.buffer.extend(data)
            self.peer.condition.notify_all()

    def close(self):
        with self.condition:
            self.closed = True
            self.condition.notify_all()
        with self.peer.condition:
            self.peer.peer_closed = True
            self.peer.condition.notify_all()


def endpoints():
    first, second = MemoryEndpoint(), MemoryEndpoint()
    first.peer, second.peer = second, first
    return first, second


def send(endpoint, identifier, operation, **fields):
    message = json.dumps({"v": 1, "id": identifier, "op": operation, **fields}).encode()
    endpoint.write_all(struct.pack(">I", len(message)) + message)


def reply(endpoint):
    size = struct.unpack(">I", endpoint.read_exact(4, 3))[0]
    if not 0 < size <= 65536:
        raise AssertionError("Owned response exceeded its bound")
    return json.loads(endpoint.read_exact(size, 3))


@contextmanager
def echo_server():
    class Echo(socketserver.BaseRequestHandler):
        def handle(self):
            while data := self.request.recv(16384):
                self.request.sendall(data)
    class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
        daemon_threads = True
    with Server(("127.0.0.1", 0), Echo) as server:
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05})
        thread.start()
        try:
            yield server.server_address[1]
        finally:
            server.shutdown()
            thread.join(timeout=2)


class WindowsBrokerTests(unittest.TestCase):
    def test_failed_connects_release_reservations_before_recovery(self):
        client, server = endpoints()
        original = asyncio.open_connection
        failures = 0

        async def fail_then_recover(*args, **kwargs):
            nonlocal failures
            failures += 1
            if failures <= 70:
                raise ConnectionRefusedError("Controlled diagnostic connect failure")
            return await original(*args, **kwargs)

        with echo_server() as port, patch("win_broker.asyncio.open_connection", fail_then_recover):
            with DiagnosticBroker(server, port=port) as broker:
                for identifier in range(1, 71):
                    send(client, identifier, "connect", connection=identifier, ip="127.0.0.1", port=port)
                    self.assertEqual(reply(client)["error"], "closed")
                    self.assertFalse(broker.streams)
                send(client, 71, "connect", connection=71, ip="127.0.0.1", port=port)
                self.assertTrue(reply(client)["ok"])
                client.close()
        self.assertEqual(broker.report["connects"], 1)
        self.assertEqual(broker.report["remaining_connections"], 0)

    def test_real_owned_loopback_echo_then_eof_cleans_connections(self):
        client, server = endpoints()
        with echo_server() as port:
            with DiagnosticBroker(server, port=port) as broker:
                send(client, 1, "connect", connection=1, ip="127.0.0.1", port=port)
                self.assertTrue(reply(client)["ok"])
                send(client, 2, "write", connection=1, data=base64.b64encode(b"owned nonce").decode())
                self.assertEqual(reply(client)["count"], 11)
                send(client, 3, "read", connection=1, limit=100)
                self.assertEqual(base64.b64decode(reply(client)["data"]), b"owned nonce")
                send(client, 4, "close", connection=1)
                self.assertTrue(reply(client)["ok"])
                client.close()
        self.assertEqual(broker.report["remaining_connections"], 0)
        self.assertIsNone(broker.report["error_type"])
        self.assertFalse(broker.thread.is_alive())

    def test_refuses_external_destinations_and_dns_without_host_resolution(self):
        client, server = endpoints()
        with DiagnosticBroker(server, port=54321) as broker:
            send(client, 1, "resolve", host="example.com")
            self.assertEqual(reply(client)["error"], "rejected")
            send(client, 2, "connect", connection=1, ip="8.8.8.8", port=53)
            self.assertEqual(reply(client)["error"], "rejected")
            client.close()
        self.assertEqual(broker.report["connects"], 0)

    def test_pause_rejects_new_connections_and_restore_is_explicit(self):
        client, server = endpoints()
        with echo_server() as port:
            with DiagnosticBroker(server, port=port) as broker:
                broker.set_enabled(False)
                send(client, 1, "connect", connection=1, ip="127.0.0.1", port=port)
                self.assertEqual(reply(client)["error"], "rejected")
                broker.set_enabled(True)
                send(client, 2, "connect", connection=2, ip="127.0.0.1", port=port)
                self.assertTrue(reply(client)["ok"])
                client.close()
        self.assertEqual(broker.report["remaining_connections"], 0)

    def test_reused_connection_id_closes_endpoint(self):
        client, server = endpoints()
        with DiagnosticBroker(server, port=54321) as broker:
            send(client, 1, "connect", connection=1, ip="8.8.8.8", port=53)
            reply(client)
            send(client, 2, "connect", connection=1, ip="8.8.8.8", port=53)
            broker.thread.join(timeout=3)
        self.assertEqual(broker.report["error_type"], "ValueError")
        self.assertEqual(broker.report["remaining_connections"], 0)

    def test_malformed_requests_fail_before_unknown_connection_lookup(self):
        valid = {"v": 1, "id": 1, "op": "read", "connection": 100, "limit": 1}
        for message in ({**valid, "extra": 1}, {**valid, "limit": True},
                        {**valid, "connection": 0}, {**valid, "op": "udp"},
                        {"v": 1, "id": 1, "op": "connect", "connection": 1, "ip": "::1", "port": 443},
                        {"v": 1, "id": 1, "op": "write", "connection": 1, "data": "YQ==\n"}):
            with self.assertRaises(ValueError):
                validate(message)


if __name__ == "__main__":
    unittest.main()
