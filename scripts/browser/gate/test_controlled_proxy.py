import socket
import struct
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from controlled_proxy import ControlledProxy, receive
from doh_fixture import public_answers, question


def dns_question(host="example.com"):
    name = b"".join(bytes([len(label)]) + label.encode() for label in host.split(".")) + b"\x00"
    return struct.pack(">6H", 7, 0x100, 1, 0, 0, 0) + name + b"\x00\x01\x00\x01"


def dns_response(query, address):
    return (struct.pack(">6H", 7, 0x8180, 1, 1, 0, 0) + query[12:] + b"\xc0\x0c" +
            struct.pack(">HHIH", 1, 1, 30, 4) + socket.inet_aton(address))


def name_bytes(host):
    return b"".join(bytes([len(label)]) + label.encode() for label in host.split(".")) + b"\x00"


def record(owner, kind, data):
    return owner + struct.pack(">HHIH", kind, 1, 30, len(data)) + data


def authenticate(proxy, password=None):
    stream = socket.create_connection(("127.0.0.1", proxy.port), timeout=2)
    stream.sendall(b"\x05\x01\x02")
    if receive(stream, 2) != b"\x05\x02":
        raise AssertionError("Controlled SOCKS authentication was not required")
    password = proxy.password if password is None else password
    stream.sendall(b"\x01" + bytes([len(proxy.username)]) + proxy.username +
                   bytes([len(password)]) + password)
    return stream


class ControlledProxyTests(unittest.TestCase):
    def test_handler_capacity_is_bounded_and_sets_listen_backlog(self):
        for value in (0, 129, True, "32"):
            with self.assertRaises(ValueError):
                ControlledProxy(max_handlers=value)
        proxy = ControlledProxy(max_handlers=128)
        try:
            self.assertEqual(proxy.server.request_queue_size, 128)
        finally:
            proxy.server.server_close()

    def test_dns_allowlist_refuses_other_names_types_and_trailing_data(self):
        self.assertEqual(question(dns_question()), "example.com")
        for packet in (dns_question("claude.ai"), dns_question()[:-4] + b"\x00\x1c\x00\x01",
                       dns_question() + b"x", b"x" * 513):
            with self.assertRaises(ValueError):
                question(packet)

    def test_dns_bridge_refuses_private_answers_and_mismatched_questions(self):
        query = dns_question()
        self.assertEqual(public_answers(query, dns_response(query, "93.184.215.14")), {"93.184.215.14"})
        for packet in (dns_response(query, "127.0.0.1"), dns_response(query, "198.18.0.1"),
                       dns_response(dns_question("expired.badssl.com"), "93.184.215.14"),
                       dns_response(query, "93.184.215.14") + b"x"):
            with self.assertRaises(ValueError):
                public_answers(query, packet)

    def test_dns_allowlist_ignores_unrelated_answers_and_additional_addresses(self):
        query = dns_question()
        answer = record(b"\xc0\x0c", 1, socket.inet_aton("93.184.215.14"))
        unrelated = record(name_bytes("unrelated.example"), 1, socket.inet_aton("1.1.1.1"))
        packet = struct.pack(">6H", 7, 0x8180, 1, 2, 0, 1) + query[12:] + answer + unrelated + unrelated
        self.assertEqual(public_answers(query, packet), {"93.184.215.14"})
        only_unrelated = struct.pack(">6H", 7, 0x8180, 1, 1, 0, 0) + query[12:] + unrelated
        with self.assertRaises(ValueError):
            public_answers(query, only_unrelated)

    def test_dns_follows_only_one_bounded_cname_chain_and_refuses_loops(self):
        query = dns_question()
        alias = name_bytes("cdn.example")
        header = struct.pack(">6H", 7, 0x8180, 1, 2, 0, 0) + query[12:]
        cname = record(b"\xc0\x0c", 5, alias)
        address = record(alias, 1, socket.inet_aton("93.184.215.14"))
        self.assertEqual(public_answers(query, header + cname + address), {"93.184.215.14"})
        for packet in (header + cname + record(alias, 5, b"\xc0\x0c"),
                       header + record(b"\xc0\x0c", 5, b"\xc0\xff") + address,
                       header + cname + cname):
            with self.assertRaises(ValueError):
                public_answers(query, packet)

    def test_proxy_rejects_wrong_authentication_before_connect(self):
        with ControlledProxy() as proxy:
            with authenticate(proxy, password=b"wrong") as stream:
                self.assertEqual(receive(stream, 2), b"\x01\x01")
        self.assertEqual(proxy.report["remaining_streams"], 0)

    def test_proxy_refuses_private_destination_and_unknown_public_ip(self):
        with ControlledProxy() as proxy:
            for address in ("127.0.0.1", "1.1.1.1"):
                with authenticate(proxy) as stream:
                    self.assertEqual(receive(stream, 2), b"\x01\x00")
                    stream.sendall(b"\x05\x01\x00\x01" + socket.inet_aton(address) + struct.pack(">H", 443))
                    self.assertEqual(receive(stream, 10)[1], 2)
        self.assertEqual(proxy.report["rejected"], 2)
        self.assertEqual(proxy.report["remaining_streams"], 0)

    def test_dns_uses_explicit_bridge_and_pause_revokes_connections(self):
        query = dns_question()
        response = dns_response(query, "93.184.215.14")
        with patch("controlled_proxy.exchange", return_value=(response, {"93.184.215.14"})) as bridge:
            with ControlledProxy() as proxy:
                with authenticate(proxy) as stream:
                    self.assertEqual(receive(stream, 2), b"\x01\x00")
                    stream.sendall(b"\x05\x01\x00\x01" + socket.inet_aton("8.8.8.8") + struct.pack(">H", 53))
                    self.assertEqual(receive(stream, 10)[1], 0)
                    stream.sendall(struct.pack(">H", len(query)) + query)
                    self.assertEqual(receive(stream, struct.unpack(">H", receive(stream, 2))[0]), response)
                self.assertEqual(proxy.report["dns_queries"], 1)
                bridge.assert_called_once_with(query)
                proxy.set_enabled(False)
                with authenticate(proxy) as stream:
                    self.assertEqual(receive(stream, 2), b"\x01\x00")
                    stream.sendall(b"\x05\x01\x00\x01" + socket.inet_aton("93.184.215.14") + struct.pack(">H", 443))
                    self.assertEqual(receive(stream, 10)[1], 2)
        self.assertEqual(proxy.report["remaining_streams"], 0)

    def test_connect_accepted_before_pause_cannot_complete_after_restore(self):
        connecting = threading.Event()
        release = threading.Event()

        class PendingUpstream:
            closed = False

            def settimeout(self, _):
                pass

            def connect(self, _):
                connecting.set()
                if not release.wait(timeout=2):
                    raise TimeoutError("Controlled pending connect was not released")

            def shutdown(self, _):
                pass

            def close(self):
                self.closed = True

        upstream = PendingUpstream()
        with ControlledProxy() as proxy:
            proxy.addresses.add("93.184.215.14")
            controlled_socket = SimpleNamespace(socket=lambda *_: upstream, AF_INET=socket.AF_INET,
                                                SOCK_STREAM=socket.SOCK_STREAM, inet_ntoa=socket.inet_ntoa,
                                                SHUT_RDWR=socket.SHUT_RDWR)
            with patch("controlled_proxy.socket", controlled_socket):
                with authenticate(proxy) as stream:
                    self.assertEqual(receive(stream, 2), b"\x01\x00")
                    stream.sendall(b"\x05\x01\x00\x01" + socket.inet_aton("93.184.215.14") + struct.pack(">H", 443))
                    self.assertTrue(connecting.wait(timeout=1))
                    proxy.set_enabled(False)
                    proxy.set_enabled(True)
                    release.set()
                    self.assertEqual(stream.recv(10), b"")
        self.assertTrue(upstream.closed)
        self.assertEqual(proxy.report["tcp_443_streams"], 0)
        self.assertEqual(proxy.report["remaining_streams"], 0)


if __name__ == "__main__":
    unittest.main()
