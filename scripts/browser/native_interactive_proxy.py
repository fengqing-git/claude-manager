"""Bounded authenticated web proxy for the private production browser fixture."""

from __future__ import annotations

import hmac
import ipaddress
import select
import socket
import struct
import time
import urllib.request

from controlled_proxy import ControlledProxy, receive
from doh_fixture import MAX_DNS, read_name


def question_fields(packet):
    if not 17 <= len(packet) <= 512:
        raise ValueError("Invalid DNS size")
    identifier, flags, questions, answers, authorities, additional = struct.unpack_from(">6H", packet)
    if flags & 0xf800 or questions != 1 or answers or authorities or additional:
        raise ValueError("Only a single ordinary DNS question is accepted")
    name, end = read_name(packet, 12, compressed=False)
    if not name or end + 4 != len(packet):
        raise ValueError("Only one uncompressed question is accepted")
    kind, klass = struct.unpack_from(">HH", packet, end)
    if not kind or not klass:
        raise ValueError("Invalid DNS question type")
    return identifier, flags, name, kind, klass

def dns_question(packet):
    _, _, name, kind, klass = question_fields(packet)
    if (kind, klass) != (1, 1):
        raise ValueError("Only an IN A question is accepted")
    return name

def dns_error(packet, code):
    identifier, flags, _, _, _ = question_fields(packet)
    return struct.pack(">6H", identifier, 0x8080 | (flags & 0x100) | code, 1, 0, 0, 0) + packet[12:]

def dns_addresses(query, response):
    host = dns_question(query)
    if not 12 <= len(response) <= MAX_DNS:
        raise ValueError("Invalid DNS response size")
    identifier, flags, questions, answers, authorities, additional = struct.unpack_from(">6H", response)
    if (identifier != struct.unpack_from(">H", query)[0] or flags & 0xfa0f != 0x8000
            or questions != 1 or not 1 <= answers <= 64 or authorities + additional > 64):
        raise ValueError("Invalid DNS response header")
    response_host, offset = read_name(response, 12)
    offset += 4
    if response_host != host or response[12:offset] != query[12:]:
        raise ValueError("DNS response changed the question")
    records = {}
    for number in range(answers + authorities + additional):
        owner, offset = read_name(response, offset)
        if offset + 10 > len(response):
            raise ValueError("Truncated DNS record")
        kind, klass, _, size = struct.unpack_from(">HHIH", response, offset)
        offset += 10
        if offset + size > len(response):
            raise ValueError("Truncated DNS value")
        record = records.setdefault(owner, {"addresses": set(), "aliases": []})
        if kind == klass == 1:
            if size != 4:
                raise ValueError("Invalid IPv4 DNS record")
            address = ipaddress.IPv4Address(response[offset:offset + size])
            if not address.is_global or address.is_multicast:
                raise ValueError("Non-public DNS address refused")
            if number < answers:
                record["addresses"].add(str(ipaddress.IPv4Address(response[offset:offset + size])))
        elif kind == 5 and klass == 1:
            alias, end = read_name(response, offset)
            if end != offset + size:
                raise ValueError("Invalid CNAME length")
            if number < answers:
                record["aliases"].append(alias)
        offset += size
    if offset != len(response):
        raise ValueError("Trailing DNS data")
    visited = set()
    for _ in range(9):
        if host in visited:
            break
        visited.add(host)
        record = records.get(host, {"addresses": set(), "aliases": []})
        if record["addresses"] and not record["aliases"] and len(record["addresses"]) <= 16:
            return record["addresses"]
        if record["addresses"] or len(record["aliases"]) != 1:
            break
        host = record["aliases"][0]
    raise ValueError("DNS answer does not match its question chain")

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None

def exchange(query):
    dns_question(query)
    endpoint = "https://dns.google/dns-query"
    request = urllib.request.Request(endpoint, data=query, method="POST", headers={
        "Content-Type": "application/dns-message", "Accept": "application/dns-message",
        "User-Agent": "cm-browser-controlled-interactive/1"})
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    with opener.open(request, timeout=8) as response:
        if (response.status != 200 or response.geturl() != endpoint
                or response.headers.get_content_type() != "application/dns-message"):
            raise ValueError("DNS upstream changed")
        packet = response.read(MAX_DNS + 1)
    return packet, dns_addresses(query, packet)

class InteractiveProxy(ControlledProxy):
    """Same bounded authenticated fixture, with public DNS and web ports only."""

    def __init__(self, duration):
        super().__init__(max_handlers=128)
        self.deadline = time.monotonic() + duration
        self.report["kind"] = "authenticated_interactive_public_dns_web_ports_only"
        self.report["tcp_80_streams"] = 0
        self.report["stage_errors"] = {}
        self.report["dns_failures"] = 0

    def _serve_dns(self, stream):
        deadline = min(self.deadline, time.monotonic() + 30)
        for _ in range(64):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return
            stream.settimeout(min(10, remaining))
            try:
                length = struct.unpack(">H", receive(stream, 2))[0]
            except ConnectionError:
                return
            if not 17 <= length <= 512:
                raise ValueError("Invalid DNS frame size")
            query = receive(stream, length)
            _, _, _, kind, klass = question_fields(query)
            addresses = set()
            if (kind, klass) == (1, 1):
                try:
                    response, addresses = exchange(query)
                except (OSError, ValueError):
                    with self.lock:
                        self.report["dns_failures"] += 1
                    response = dns_error(query, 2)
            else:
                response = dns_error(query, 5)
            with self.lock:
                if not self.enabled or len(self.addresses | addresses) > 4096:
                    raise ValueError("DNS fixture address limit exceeded")
                self.addresses.update(addresses)
                self.report["dns_queries"] += 1
            stream.sendall(struct.pack(">H", len(response)) + response)

    def _serve(self, stream):
        stage = ["greeting"]
        try:
            self._serve_connection(stream, stage)
        except (OSError, ValueError, UnicodeError) as error:
            number = getattr(error, "errno", None)
            number = number if type(number) is int and -4096 <= number <= 4096 else None
            key = f"{stage[0]}|{type(error).__name__}|{number}"
            with self.lock:
                counts = self.report["stage_errors"]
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
        username = receive(stream, receive(stream, 1)[0])
        password = receive(stream, receive(stream, 1)[0])
        valid = hmac.compare_digest(username, self.username) & hmac.compare_digest(password, self.password)
        stream.sendall(b"\x01" + (b"\x00" if valid else b"\x01"))
        if not valid or receive(stream, 4) != b"\x05\x01\x00\x01":
            return
        stage[0] = "connect_request"
        address, port = socket.inet_ntoa(receive(stream, 4)), struct.unpack(">H", receive(stream, 2))[0]
        with self.lock:
            allowed = self.enabled and time.monotonic() < self.deadline and (
                (address in {"8.8.8.8", "1.1.1.1"} and port == 53)
                or (address in self.addresses and port in {80, 443}))
            if not allowed:
                self.report["rejected"] += 1
        if not allowed:
            stream.sendall(b"\x05\x02\x00\x01" + b"\x00" * 6)
            return
        if port == 53:
            stream.sendall(b"\x05\x00\x00\x01" + b"\x00" * 6)
            stage[0] = "dns"
            return self._serve_dns(stream)
        upstream = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        upstream.settimeout(8)
        with self.lock:
            if not self.enabled:
                upstream.close()
                return
            self.streams.add(upstream)
        try:
            stage[0] = "upstream_connect"
            upstream.connect((address, port))
            with self.lock:
                if not self.enabled or time.monotonic() >= self.deadline:
                    return
                self.report[f"tcp_{port}_streams"] += 1
            stream.sendall(b"\x05\x00\x00\x01" + b"\x00" * 6)
            stage[0] = "relay"
            while time.monotonic() < self.deadline:
                for source in select.select([stream, upstream], [], [], 1)[0]:
                    data = source.recv(16384)
                    if not data:
                        return
                    (upstream if source is stream else stream).sendall(data)
        finally:
            with self.lock:
                self.streams.discard(upstream)
            upstream.close()
