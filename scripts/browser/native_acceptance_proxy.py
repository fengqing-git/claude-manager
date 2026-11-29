"""Bounded SOCKS and DNS service for the private native acceptance fixture."""

from __future__ import annotations

import copy
import hmac
import ipaddress
import select
import socket
import struct
import threading
import time

from controlled_proxy import ControlledProxy, receive
from doh_fixture import HOSTS, exchange, question, read_name


def dns_policy_reply(query):
    if not 17 <= len(query) <= 512:
        raise ValueError("Bounded diagnostic DNS required")
    identifier, flags, count, answers, authorities, additional = struct.unpack_from(">6H", query)
    host, end = read_name(query, 12, compressed=False)
    if (flags & 0xf800 or count != 1 or answers or authorities or additional or not host
            or end + 4 != len(query)):
        raise ValueError("An ordinary single DNS question is required")
    kind, klass = struct.unpack_from(">HH", query, end)
    if kind == 0 or klass == 0:
        raise ValueError("Invalid DNS question type")
    if host in HOSTS and (kind, klass) == (1, 1):
        question(query)
        return None
    return struct.pack(">6H", identifier, 0x8085 | (flags & 0x100), 1, 0, 0, 0) + query[12:]


class VerifiedDns:
    def __init__(self):
        self.lock = threading.Lock()
        self.domains = {}

    def remember(self, query, addresses):
        host = question(query)
        checked = {str(ipaddress.IPv4Address(value)) for value in addresses}
        if not checked or any(not ipaddress.IPv4Address(value).is_global or ipaddress.IPv4Address(value).is_multicast
                              for value in checked):
            raise ValueError("Only verified public diagnostic DNS addresses may be shared")
        with self.lock:
            known = set().union(*self.domains.values(), checked)
            if len(known) > 128:
                raise ValueError("Verified diagnostic DNS address bound exceeded")
            self.domains.setdefault(host, set()).update(checked)

    def allows(self, address):
        with self.lock:
            return any(address in values for values in self.domains.values())

    def snapshot(self):
        with self.lock:
            return {host: sorted(values) for host, values in self.domains.items()}


class AcceptanceProxy(ControlledProxy):
    def __init__(self, origin_port, verified_dns=None):
        super().__init__()
        self.origin_port = origin_port
        self.verified_dns = verified_dns if verified_dns is not None else VerifiedDns()
        self.report["tunnels"] = []
        self.report["stage_errors"] = {}
        self.report["dns_refused"] = 0

    def snapshot(self):
        with self.lock:
            return {**copy.deepcopy(self.report), "enabled": self.enabled,
                    "generation": self.generation, "active_streams": len(self.streams)}

    def _serve(self, stream):
        stage = ["greeting"]
        try:
            return self._serve_connection(stream, stage)
        except (OSError, ValueError, UnicodeError) as error:
            category = type(error).__name__
            if category not in {"TimeoutError", "BrokenPipeError", "ConnectionError", "ConnectionResetError",
                                "ConnectionAbortedError", "ConnectionRefusedError", "OSError", "ValueError", "UnicodeDecodeError"}:
                category = "OSError" if isinstance(error, OSError) else "ValueError"
            number = getattr(error, "errno", None)
            number = number if type(number) is int and -4096 <= number <= 4096 else None
            key = f"{stage[0]}|{category}|{number}"
            with self.lock:
                counts = self.report.setdefault("stage_errors", {})
                key = key if key in counts or len(counts) < 63 else "overflow"
                counts[key] = min(counts.get(key, 0) + 1, 2**31 - 1)
            raise

    def _serve_connection(self, stream, stage):
        stream.settimeout(10)
        version, count = receive(stream, 2)
        if version != 5 or not count or 2 not in receive(stream, count):
            stream.sendall(b"\x05\xff")
            return
        stream.sendall(b"\x05\x02")
        stage[0] = "authentication"
        if receive(stream, 1) != b"\x01":
            return
        username, password = receive(stream, receive(stream, 1)[0]), receive(stream, receive(stream, 1)[0])
        valid = hmac.compare_digest(username, self.username) & hmac.compare_digest(password, self.password)
        stream.sendall(b"\x01" + (b"\0" if valid else b"\1"))
        if not valid:
            return
        stage[0] = "connect_request"
        if receive(stream, 4) != b"\x05\x01\x00\x01":
            return
        address, port = socket.inet_ntoa(receive(stream, 4)), struct.unpack(">H", receive(stream, 2))[0]
        dns = address in {"8.8.8.8", "1.1.1.1"} and port == 53
        local = address == "127.0.0.1" and port == self.origin_port
        with self.lock:
            generation = self.generation
            allowed = self.enabled and (dns or local or (port == 443 and self.verified_dns.allows(address)))
            if not allowed:
                self.report["rejected"] += 1
        if not allowed:
            stream.sendall(b"\x05\x02\x00\x01" + b"\0" * 6)
            return
        if dns:
            stream.sendall(b"\x05\x00\x00\x01" + b"\0" * 6)
            return self._serve_dns(stream, stage, generation)
        stage[0] = "upstream_connect"
        upstream = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        upstream.settimeout(8)
        row = {"target": address, "port": port, "local_fixture": local,
               "upstream_bytes": 0, "downstream_bytes": 0, "connected": False, "closed": False}
        with self.lock:
            if not self.enabled or generation != self.generation or len(self.report["tunnels"]) >= 256:
                upstream.close()
                return
            self.streams.add(upstream)
            self.report["tunnels"].append(row)
        try:
            upstream.connect((address, port))
            with self.lock:
                if not self.enabled or generation != self.generation:
                    return
                row["connected"] = True
                if not local:
                    self.report["tcp_443_streams"] += 1
            stage[0] = "connect_response"
            stream.sendall(b"\x05\x00\x00\x01" + b"\0" * 6)
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                stage[0] = "relay_wait"
                for source in select.select([stream, upstream], [], [], 1)[0]:
                    stage[0] = "relay_read"
                    data = source.recv(16384)
                    if not data:
                        return
                    stage[0] = "relay_write"
                    (upstream if source is stream else stream).sendall(data)
                    with self.lock:
                        row["upstream_bytes" if source is stream else "downstream_bytes"] += len(data)
        finally:
            with self.lock:
                row["closed"] = True
                self.streams.discard(upstream)
            upstream.close()

    def _serve_dns(self, stream, stage, generation):
        deadline = time.monotonic() + 30
        for number in range(64):
            if time.monotonic() >= deadline:
                return
            with self.lock:
                if not self.enabled or generation != self.generation:
                    return
            stage[0] = "dns_request"
            try:
                header = stream.recv(2)
            except TimeoutError:
                if number:
                    return
                raise
            if not header:
                return
            header += receive(stream, 2 - len(header))
            length = struct.unpack(">H", header)[0]
            if not 17 <= length <= 512:
                raise ValueError("Bounded diagnostic DNS required")
            query = receive(stream, length)
            stage[0] = "dns_policy"
            response = dns_policy_reply(query)
            if response is None:
                stage[0] = "dns_exchange"
                response, addresses = exchange(query)
                stage[0] = "dns_validation"
                with self.lock:
                    if not self.enabled or generation != self.generation:
                        return
                    self.verified_dns.remember(query, addresses)
                    self.addresses.update(addresses)
                    self.report["dns_queries"] += 1
            else:
                with self.lock:
                    self.report["dns_refused"] += 1
            stage[0] = "dns_response"
            stream.sendall(struct.pack(">H", len(response)) + response)
