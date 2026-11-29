import socket
import struct
import unittest

from turn_frames import NONCE, REALM, USERNAME, frame, integrity_valid, parse
from turn_server import TurnCanary


def tcp_frame(stream):
    def read(count):
        data = bytearray()
        while len(data) < count:
            part = stream.recv(count - len(data))
            if not part:
                raise EOFError('Incomplete fixture response')
            data.extend(part)
        return bytes(data)
    header = read(20)
    size = struct.unpack('!H', header[2:4])[0]
    if size > 4096:
        raise ValueError('Unbounded test response')
    return header + read(size)


class TurnServerTests(unittest.TestCase):
    def test_oversized_udp_evidence_identifies_the_capture_as_a_possible_prefix(self):
        with TurnCanary() as canary:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
                client.settimeout(3)
                client.sendto(b'x' * 6000, ('127.0.0.1', canary.snapshot()['transports']['udp4']['port']))
            import time
            deadline = time.monotonic() + 2
            while canary.snapshot()['transports']['udp4']['packets'] == 0 and time.monotonic() < deadline:
                time.sleep(0.01)
            row = canary.snapshot()['transports']['udp4']['observations'][0]
            self.assertTrue(row['possibly_truncated'])
            if row.get('capture_unavailable'):
                self.assertNotIn('sha256_of_capture', row)
                self.assertNotIn('captured_bytes', row)
            else:
                self.assertEqual(row['captured_bytes'], 4097)
            self.assertNotIn('sha256', row)
            self.assertNotIn('bytes', row)
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
                client.settimeout(3)
                client.sendto(frame(3, b'x' * 12), ('127.0.0.1', canary.snapshot()['transports']['udp4']['port']))
                self.assertEqual(parse(client.recv(4096))[0], 0x0113)
            self.assertEqual(canary.snapshot()['transports']['udp4']['packets'], 2)

    def test_real_ipv4_ipv6_udp_tcp_authentication_and_cleanup(self):
        with TurnCanary() as canary:
            for name in ('udp4', 'udp6', 'tcp4', 'tcp6'):
                with self.subTest(transport=name):
                    family = socket.AF_INET if name.endswith('4') else socket.AF_INET6
                    address = '127.0.0.1' if family == socket.AF_INET else '::1'
                    kind = socket.SOCK_DGRAM if name.startswith('udp') else socket.SOCK_STREAM
                    with socket.socket(family, kind) as stream:
                        stream.settimeout(3)
                        stream.connect((address, canary.snapshot()['transports'][name]['port']))
                        request = frame(3, b'x' * 12, [(0x0019, b'\x11\0\0\0')])
                        stream.sendall(request)
                        response = stream.recv(4096) if kind == socket.SOCK_DGRAM else tcp_frame(stream)
                        values = {key: value for key, value, _ in parse(response)[2]}
                        self.assertEqual(values[0x0009][2:4], b'\x04\x01')
                        request = frame(3, b'y' * 12, [(USERNAME, canary.credentials.username),
                            (REALM, values[REALM]), (NONCE, values[NONCE])], key=canary.credentials.key)
                        if kind == socket.SOCK_STREAM:
                            for offset in range(0, len(request), 7):
                                stream.sendall(request[offset:offset + 7])
                        else:
                            stream.sendall(request)
                        response = stream.recv(4096) if kind == socket.SOCK_DGRAM else tcp_frame(stream)
                        self.assertTrue(integrity_valid(response, canary.credentials.key))
                        self.assertEqual({key: value for key, value, _ in parse(response)[2]}[0x0009][2:4], b'\x05\x08')
            report = canary.snapshot()
            self.assertTrue(all(row['packets'] == 2 and row['authenticated'] == 1
                                for row in report['transports'].values()))
            self.assertEqual(report['transports']['tcp4']['accepted_connections'], 1)
            self.assertEqual(report['transports']['tcp6']['accepted_connections'], 1)
            self.assertEqual(report['relay_allocations'], 0)
        report = canary.snapshot()
        self.assertTrue(report['threads_stopped'])
        self.assertEqual(report['remaining_clients'], 0)
        self.assertEqual(report['error_types'], [])

    def test_empty_listener_shutdown_does_not_invent_packets(self):
        with TurnCanary() as canary:
            configuration = canary.configuration()
            self.assertEqual(len(configuration['urls']), 4)
            self.assertTrue(all('127.0.0.1:' in url or '[::1]:' in url for url in configuration['urls']))
            snapshot = canary.snapshot()
        report = canary.snapshot()
        self.assertEqual(snapshot['transports'], report['transports'])
        self.assertTrue(all(row['packets'] == 0 and row['accepted_connections'] == 0
                            for row in report['transports'].values()))
        with self.assertRaises(RuntimeError):
            canary.configuration()

    def test_closing_an_incomplete_tcp_client_is_bounded(self):
        canary = TurnCanary().__enter__()
        client = socket.create_connection(('127.0.0.1', canary.snapshot()['transports']['tcp4']['port']), timeout=3)
        try:
            client.sendall(b'\0\x03')
            canary.close()
            self.assertTrue(canary.snapshot()['threads_stopped'])
            self.assertEqual(canary.snapshot()['remaining_clients'], 0)
        finally:
            client.close()
            canary.close()


if __name__ == '__main__':
    unittest.main()
