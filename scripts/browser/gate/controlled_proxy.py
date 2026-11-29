"""Authenticated owner-only SOCKS fixture with public HTTPS and explicit DoH DNS."""

from __future__ import annotations

import hmac
import secrets
import select
import socket
import socketserver
import struct
import threading
import time

from doh_fixture import exchange


def receive(stream, count):
    data = bytearray()
    while len(data) < count:
        chunk = stream.recv(count - len(data))
        if not chunk:
            raise ConnectionError("Controlled proxy stream closed")
        data.extend(chunk)
    return bytes(data)


class ControlledProxy:
    def __init__(self, max_handlers=32):
        if type(max_handlers) is not int or not 1 <= max_handlers <= 128:
            raise ValueError("Controlled proxy handler limit must be between 1 and 128")
        self.username = secrets.token_hex(16).encode()
        self.password = secrets.token_hex(32).encode()
        self.lock = threading.Lock()
        self.streams = set()
        self.addresses = set()
        self.enabled = True
        self.generation = 0
        self.slots = threading.BoundedSemaphore(max_handlers)
        self.report = {"kind": "authenticated_controlled_socks_with_doh_dns",
                       "dns_queries": 0, "tcp_443_streams": 0, "rejected": 0,
                       "transport_errors": 0, "remaining_streams": None,
                       "handler_limit_rejections": 0}
        fixture = self

        class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
            daemon_threads = False
            block_on_close = True
            request_queue_size = max_handlers

            def process_request(self, request, address):
                if not fixture.slots.acquire(blocking=False):
                    with fixture.lock:
                        fixture.report["handler_limit_rejections"] += 1
                    request.close()
                    return
                with fixture.lock:
                    fixture.streams.add(request)
                try:
                    super().process_request(request, address)
                except BaseException:
                    fixture._release(request)
                    raise

        class Handler(socketserver.BaseRequestHandler):
            def handle(self):
                try:
                    fixture._serve(self.request)
                except (OSError, ValueError, UnicodeError):
                    with fixture.lock:
                        fixture.report["transport_errors"] += 1
                finally:
                    fixture._release(self.request)

        self.server = Server(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever,
                                       kwargs={"poll_interval": 0.05}, daemon=True)

    def _release(self, stream):
        with self.lock:
            self.streams.discard(stream)
        self.slots.release()

    def _serve(self, stream):
        stream.settimeout(10)
        version, count = receive(stream, 2)
        if version != 5 or not count or 2 not in receive(stream, count):
            stream.sendall(b"\x05\xff")
            return
        stream.sendall(b"\x05\x02")
        if receive(stream, 1) != b"\x01":
            return
        username = receive(stream, receive(stream, 1)[0])
        password = receive(stream, receive(stream, 1)[0])
        valid = hmac.compare_digest(username, self.username) & hmac.compare_digest(password, self.password)
        stream.sendall(b"\x01" + (b"\x00" if valid else b"\x01"))
        if not valid:
            return
        if receive(stream, 4) != b"\x05\x01\x00\x01":
            return
        address = socket.inet_ntoa(receive(stream, 4))
        port = struct.unpack(">H", receive(stream, 2))[0]
        with self.lock:
            generation = self.generation
            allowed = self.enabled and ((address == "8.8.8.8" and port == 53) or
                                        (address in self.addresses and port == 443))
            if not allowed:
                self.report["rejected"] += 1
        if not allowed:
            stream.sendall(b"\x05\x02\x00\x01" + b"\x00" * 6)
            return
        if port == 53:
            stream.sendall(b"\x05\x00\x00\x01" + b"\x00" * 6)
            length = struct.unpack(">H", receive(stream, 2))[0]
            if not 17 <= length <= 512:
                raise ValueError("Invalid controlled DNS length")
            response, addresses = exchange(receive(stream, length))
            with self.lock:
                if not self.enabled or generation != self.generation:
                    return
                self.addresses.update(addresses)
                self.report["dns_queries"] += 1
            stream.sendall(struct.pack(">H", len(response)) + response)
            return
        upstream = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        upstream.settimeout(8)
        with self.lock:
            if not self.enabled or generation != self.generation:
                upstream.close()
                return
            self.streams.add(upstream)
        try:
            upstream.connect((address, port))
            with self.lock:
                if not self.enabled or generation != self.generation:
                    return
                self.report["tcp_443_streams"] += 1
            stream.sendall(b"\x05\x00\x00\x01" + b"\x00" * 6)
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                for source in select.select([stream, upstream], [], [], 1)[0]:
                    data = source.recv(16384)
                    if not data:
                        return
                    (upstream if source is stream else stream).sendall(data)
        finally:
            with self.lock:
                self.streams.discard(upstream)
            upstream.close()

    def set_enabled(self, enabled):
        with self.lock:
            self.enabled = bool(enabled)
            self.generation += 1
            streams = list(self.streams) if not enabled else []
        for stream in streams:
            try:
                stream.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.set_enabled(False)
        self.server.shutdown()
        self.thread.join(timeout=3)
        self.server.server_close()
        with self.lock:
            self.report["remaining_streams"] = len(self.streams)
