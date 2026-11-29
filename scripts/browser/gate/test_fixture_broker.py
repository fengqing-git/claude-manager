import base64
import asyncio
import json
import socket
import struct
import unittest
from urllib.parse import urlsplit
from unittest.mock import patch

from fixture import origin
from fixture_broker import FixtureBroker, MAX_FRAME


def receive(sock):
    def exact(length):
        data = bytearray()
        while len(data) < length:
            block = sock.recv(length - len(data))
            if not block:
                raise EOFError("Fixture closed")
            data.extend(block)
        return bytes(data)
    length = struct.unpack(">I", exact(4))[0]
    if not 0 < length <= MAX_FRAME:
        raise ValueError("Invalid fixture reply")
    return json.loads(exact(length))


def request(sock, identifier, operation, **fields):
    frame = json.dumps({"v": 1, "id": identifier, "op": operation, **fields}).encode()
    sock.sendall(struct.pack(">I", len(frame)) + frame)
    return receive(sock)


class FixtureTests(unittest.TestCase):
    def test_additional_owned_port_does_not_allow_other_ips_or_unlisted_ports(self):
        with origin() as first, origin() as second, origin() as third:
            ports = [urlsplit(value).port for value in (first, second, third)]
            with FixtureBroker(ports[0], additional_loopback_ports=(ports[1],)) as broker:
                broker.client.settimeout(5)
                self.assertTrue(request(broker.client, 1, "connect", connection=1,
                                        ip="127.0.0.1", port=ports[1])["ok"])
                self.assertEqual(request(broker.client, 2, "connect", connection=2,
                                         ip="8.8.8.8", port=ports[1])["error"], "rejected")
                self.assertEqual(request(broker.client, 3, "connect", connection=3,
                                         ip="127.0.0.1", port=ports[2])["error"], "rejected")
                self.assertEqual(request(broker.client, 4, "connect", connection=4,
                                         ip="::1", port=ports[1])["error"], "rejected")
            self.assertEqual(broker.report["additional_loopback_connects"], {str(ports[1]): 1})
            self.assertEqual(broker.report["remaining_connections"], 0)

    def test_additional_port_scope_is_bounded_and_checked_before_opening_pipes(self):
        for ports in ([1234], (True,), (0,), (65536,), (1234, 1234), (54321,), (1, 2, 3, 4, 5)):
            with self.subTest(ports=ports), self.assertRaises(ValueError):
                FixtureBroker(54321, additional_loopback_ports=ports)

    def test_failed_connects_release_slots_before_the_listener_recovers(self):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
            port = listener.getsockname()[1]
            original = asyncio.open_connection
            failing = True

            async def connect(*arguments, **options):
                # Inject refusals instead of depending on the host firewall's RST policy.
                if "sock" not in options and failing:
                    raise ConnectionRefusedError("Owned diagnostic backend is unavailable")
                return await original(*arguments, **options)

            with patch("fixture_broker.asyncio.open_connection", new=connect):
                with FixtureBroker(port) as broker:
                    broker.client.settimeout(5)
                    for identifier in range(1, 71):
                        reply = request(broker.client, identifier, "connect", connection=identifier,
                                        ip="127.0.0.1", port=port)
                        self.assertEqual(reply.get("error"), "closed")
                    failing = False
                    self.assertTrue(request(broker.client, 71, "connect", connection=71,
                                            ip="127.0.0.1", port=port)["ok"])
                    self.assertTrue(request(broker.client, 72, "close", connection=71)["ok"])
            self.assertEqual(broker.report["connects"], 1)
            self.assertEqual(broker.report["remaining_connections"], 0)
            self.assertIsNone(broker.report["error_type"])

    def test_rejects_every_destination_except_the_owned_fixture(self):
        with origin() as url:
            port = urlsplit(url).port
            with FixtureBroker(port) as broker:
                broker.client.settimeout(5)
                result = request(broker.client, 1, "connect", connection=1, ip="8.8.8.8", port=443)
                self.assertFalse(result["ok"])
                self.assertEqual(result["error"], "rejected")
                result = request(broker.client, 2, "connect", connection=2, ip="127.0.0.1", port=port)
                self.assertTrue(result["ok"])
                data = base64.b64encode(b"GET /gate/test HTTP/1.0\r\nHost: localhost\r\n\r\n").decode()
                self.assertTrue(request(broker.client, 3, "write", connection=2, data=data)["ok"])
                reply = request(broker.client, 4, "read", connection=2, limit=4096)
                self.assertTrue(base64.b64decode(reply["data"]).startswith(b"HTTP/1.0 200"))
            self.assertTrue(broker.report["stopped"])
            self.assertEqual(broker.report["remaining_connections"], 0)
            self.assertIsNone(broker.report["error_type"])

    def test_refuses_external_dns_without_using_the_system_resolver(self):
        with FixtureBroker(54321) as broker:
            broker.client.settimeout(5)
            result = request(broker.client, 1, "resolve", host="example.com")
            self.assertEqual(result["error"], "rejected")
            result = request(broker.client, 2, "resolve", host="localhost")
            self.assertEqual(result["addresses"], ["127.0.0.1"])
        self.assertEqual(broker.report["connects"], 0)

    def test_invalid_protocol_closes_the_private_endpoint(self):
        for payload in (b'{"v":1,"v":1,"id":1,"op":"resolve","host":"localhost"}',
                        b'{"v":1,"id":true,"op":"resolve","host":"localhost"}'):
            with self.subTest(payload=payload), FixtureBroker(54321) as broker:
                broker.client.settimeout(5)
                broker.client.sendall(struct.pack(">I", len(payload)) + payload)
                self.assertEqual(broker.client.recv(1), b"")


if __name__ == "__main__":
    unittest.main()
