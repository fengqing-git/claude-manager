"""Loopback-only authenticated SOCKS fixture; no upstream sockets are opened."""

import hmac
import secrets
import socketserver
import struct
import threading


def exact(stream, count):
    result = bytearray()
    while len(result) < count:
        block = stream.recv(count - len(result))
        if not block:
            raise EOFError("Owned SOCKS fixture closed")
        result.extend(block)
    return bytes(result)


class MockSocks:
    def __init__(self):
        self.username, self.password = secrets.token_hex(8), secrets.token_hex(16)
        self.lock = threading.Lock()
        self.report = {"authenticated": 0, "dns_queries": 0, "echo_connections": 0,
                       "bytes_echoed": 0, "active_connections": 0, "error_types": [],
                       "external_network_used": False, "credentials_logged": False}
        owner = self

        class Handler(socketserver.BaseRequestHandler):
            def handle(self):
                with owner.lock:
                    owner.report["active_connections"] += 1
                self.request.settimeout(10)
                try:
                    owner.handle(self.request)
                except Exception as error:
                    owner.report["error_types"].append(type(error).__name__)
                finally:
                    with owner.lock:
                        owner.report["active_connections"] -= 1

        class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
            daemon_threads = True
            block_on_close = False

        self.server = Server(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)

    def handle(self, stream):
        version, methods = exact(stream, 2)
        if version != 5 or not 1 <= methods <= 16 or 2 not in exact(stream, methods):
            raise ValueError("Owned authenticated SOCKS greeting required")
        stream.sendall(b"\x05\x02")
        version, length = exact(stream, 2)
        user = exact(stream, length)
        password = exact(stream, exact(stream, 1)[0])
        if version != 1 or not hmac.compare_digest(user, self.username.encode()) or not hmac.compare_digest(password, self.password.encode()):
            raise ValueError("Owned SOCKS authentication differed")
        stream.sendall(b"\x01\x00")
        with self.lock:
            self.report["authenticated"] += 1
        header = exact(stream, 4)
        if header != b"\x05\x01\x00\x01":
            raise ValueError("Owned SOCKS IPv4 CONNECT required")
        address, port = exact(stream, 4), struct.unpack(">H", exact(stream, 2))[0]
        destination = (address, port)
        if destination not in {(b"\x08\x08\x08\x08", 53), (b"\x01\x01\x01\x01", 443)}:
            raise ValueError("Owned SOCKS destination escaped the fixture")
        stream.sendall(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x01")
        if port == 53:
            length = struct.unpack(">H", exact(stream, 2))[0]
            if not 12 <= length <= 16384:
                raise ValueError("Bounded owned DNS question required")
            query = exact(stream, length)
            if query[4:12] != b"\x00\x01\x00\x00\x00\x00\x00\x00" or query[-4:] != b"\x00\x01\x00\x01":
                raise ValueError("Ordinary owned IN A DNS question required")
            response = (query[:2] + b"\x81\x80\x00\x01\x00\x01\x00\x00\x00\x00" + query[12:] +
                        b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x1e\x00\x04\x01\x01\x01\x01")
            stream.sendall(struct.pack(">H", len(response)) + response)
            self.report["dns_queries"] += 1
            return
        self.report["echo_connections"] += 1
        while block := stream.recv(16384):
            stream.sendall(block)
            self.report["bytes_echoed"] += len(block)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=3)
