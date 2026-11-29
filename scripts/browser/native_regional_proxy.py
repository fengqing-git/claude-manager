"""Allowlisted InteractiveProxy variant for regional and real GeoIP checks."""

from __future__ import annotations

import hmac
import select
import socket
import struct
import time
import secrets

from native_interactive_proxy import InteractiveProxy, dns_error, exchange, question_fields
from controlled_proxy import receive

LOCATION_HOSTS = frozenset({"www.cloudflare.com", "api.ipify.org", "checkip.amazonaws.com", "ipwho.is"})
ECHO_HOSTS = frozenset({"httpbingo.org", "httpbin.org"})


class RegionalProxy(InteractiveProxy):
    def __init__(self, duration, echo_host):
        if echo_host not in ECHO_HOSTS:
            raise ValueError("Unknown regional header echo service")
        super().__init__(duration)
        self.allowed = LOCATION_HOSTS | {"example.com", echo_host}
        self.by_host = {}
        self.report.update(kind="allowlisted_interactive_regional_fixture", dns_hosts={},
                           domain_requests={}, domain_connections={}, bytes_to_upstream=0,
                           bytes_from_upstream=0, refused_dns=0)

    def snapshot(self):
        with self.lock:
            return {key: dict(value) if isinstance(value, dict) else value
                    for key, value in self.report.items()}

    def _lookup(self, query):
        _, _, name, kind, klass = question_fields(query)
        if name not in self.allowed or (kind, klass) != (1, 1):
            with self.lock:
                self.report["refused_dns"] += 1
            return dns_error(query, 5), set()
        response, addresses = exchange(query)
        with self.lock:
            if len(self.addresses | addresses) > 128:
                raise ValueError("Regional DNS address bound exceeded")
            self.addresses.update(addresses)
            self.by_host[name] = set(addresses)
            counts = self.report["dns_hosts"]
            counts[name] = counts.get(name, 0) + 1
        return response, addresses

    def _resolve(self, host):
        if host not in self.allowed:
            raise ValueError("Domain is outside the regional fixture")
        labels = b"".join(bytes([len(label)]) + label.encode("ascii") for label in host.split("."))
        query = secrets.token_bytes(2) + struct.pack(">5H", 0x100, 1, 0, 0, 0) + labels + b"\0\0\1\0\1"
        return self._lookup(query)[1]

    def _serve_dns(self, stream):
        deadline = min(self.deadline, time.monotonic() + 30)
        for _ in range(64):
            if time.monotonic() >= deadline:
                return
            stream.settimeout(min(8, deadline - time.monotonic()))
            try:
                length = struct.unpack(">H", receive(stream, 2))[0]
            except ConnectionError:
                return
            if not 17 <= length <= 512:
                raise ValueError("Invalid regional DNS frame")
            query = receive(stream, length)
            try:
                response, _ = self._lookup(query)
            except (OSError, ValueError):
                response = dns_error(query, 2)
                with self.lock:
                    self.report["dns_failures"] += 1
            with self.lock:
                self.report["dns_queries"] += 1
            stream.sendall(struct.pack(">H", len(response)) + response)

    def _serve_connection(self, stream, stage):
        stream.settimeout(10)
        version, count = receive(stream, 2)
        if version != 5 or not count or 2 not in receive(stream, count):
            stream.sendall(b"\5\xff")
            return
        stream.sendall(b"\5\2")
        stage[0] = "authentication"
        if receive(stream, 1) != b"\1":
            return
        username = receive(stream, receive(stream, 1)[0])
        password = receive(stream, receive(stream, 1)[0])
        valid = hmac.compare_digest(username, self.username) & hmac.compare_digest(password, self.password)
        stream.sendall(b"\1" + (b"\0" if valid else b"\1"))
        if not valid:
            return
        stage[0] = "connect_request"
        header = receive(stream, 4)
        if header[:3] != b"\5\1\0" or header[3] not in (1, 3):
            return
        host = None
        if header[3] == 1:
            addresses = {socket.inet_ntoa(receive(stream, 4))}
        else:
            size = receive(stream, 1)[0]
            if not 1 <= size <= 253:
                raise ValueError("Invalid SOCKS domain length")
            host = receive(stream, size).decode("ascii")
            addresses = set()
        port = struct.unpack(">H", receive(stream, 2))[0]
        with self.lock:
            active = self.enabled and time.monotonic() < self.deadline
            allowed = active and ((host in self.allowed and port == 443) if host else (
                (addresses <= {"8.8.8.8", "1.1.1.1"} and port == 53)
                or (addresses <= self.addresses and port == 443)))
            if not allowed:
                self.report["rejected"] += 1
        if not allowed:
            stream.sendall(b"\5\2\0\1" + b"\0" * 6)
            return
        if port == 53:
            stream.sendall(b"\5\0\0\1" + b"\0" * 6)
            stage[0] = "dns"
            return self._serve_dns(stream)
        if host:
            stage[0] = "domain_dns"
            with self.lock:
                counts = self.report["domain_requests"]
                counts[host] = counts.get(host, 0) + 1
            addresses = self._resolve(host)
        upstream = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        upstream.settimeout(8)
        with self.lock:
            if not self.enabled:
                upstream.close()
                return
            self.streams.add(upstream)
        try:
            stage[0] = "upstream_connect"
            upstream.connect((sorted(addresses)[0], port))
            with self.lock:
                self.report["tcp_443_streams"] += 1
                if host:
                    counts = self.report["domain_connections"]
                    counts[host] = counts.get(host, 0) + 1
            stream.sendall(b"\5\0\0\1" + b"\0" * 6)
            stage[0] = "relay"
            while time.monotonic() < self.deadline:
                for source in select.select([stream, upstream], [], [], 1)[0]:
                    data = source.recv(16384)
                    if not data:
                        return
                    (upstream if source is stream else stream).sendall(data)
                    key = "bytes_to_upstream" if source is stream else "bytes_from_upstream"
                    with self.lock:
                        self.report[key] += len(data)
        finally:
            with self.lock:
                self.streams.discard(upstream)
            upstream.close()
