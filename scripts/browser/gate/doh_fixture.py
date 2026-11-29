"""Strict DNS-over-HTTPS bridge for two public diagnostic names, never production."""

from __future__ import annotations

import ipaddress
import re
import struct
import urllib.request

HOSTS = frozenset({"example.com", "expired.badssl.com"})
MAX_DNS = 16384


def question(packet):
    if not 17 <= len(packet) <= 512:
        raise ValueError("Invalid diagnostic DNS size")
    _, flags, count, answers, authorities, additional = struct.unpack_from(">6H", packet)
    if flags & 0xf800 or count != 1 or answers or authorities or additional:
        raise ValueError("Only ordinary single DNS questions are accepted")
    host, offset = read_name(packet, 12, compressed=False)
    if offset + 4 != len(packet) or packet[offset:] != b"\x00\x01\x00\x01":
        raise ValueError("Only an uncompressed IN A question is accepted")
    if host not in HOSTS:
        raise ValueError("Diagnostic DNS name is not allowed")
    return host


def read_name(packet, offset, compressed=True):
    labels = []
    visited = set()
    end = None
    for _ in range(128):
        if offset >= len(packet) or offset in visited:
            break
        visited.add(offset)
        size = packet[offset]
        offset += 1
        if size == 0:
            name = ".".join(labels)
            if len(name) > 253:
                break
            return name, offset if end is None else end
        if size & 0xc0 == 0xc0:
            if not compressed or offset >= len(packet):
                break
            target = (size & 0x3f) << 8 | packet[offset]
            if target >= offset - 1:
                break
            if end is None:
                end = offset + 1
            offset = target
            continue
        if size > 63 or offset + size > len(packet):
            break
        label = packet[offset:offset + size]
        if not re.fullmatch(rb"[a-zA-Z0-9_-]+", label):
            break
        labels.append(label.decode("ascii").lower())
        offset += size
    raise ValueError("Invalid diagnostic DNS response name")


def public_answers(query, response):
    if not 12 <= len(response) <= MAX_DNS:
        raise ValueError("Invalid diagnostic DNS response size")
    identifier, flags, questions, answers, authorities, additional = struct.unpack_from(">6H", response)
    if (identifier != struct.unpack_from(">H", query)[0] or flags & 0xfa0f != 0x8000
            or questions != 1 or not 1 <= answers <= 64 or authorities + additional > 64):
        raise ValueError("Invalid diagnostic DNS response")
    host = question(query)
    response_host, offset = read_name(response, 12)
    offset += 4
    if response_host != host or response[12:offset] != query[12:]:
        raise ValueError("Diagnostic DNS response question changed")
    records = {}
    for number in range(answers + authorities + additional):
        owner, offset = read_name(response, offset)
        if offset + 10 > len(response):
            raise ValueError("Truncated diagnostic DNS record")
        kind, klass, _, size = struct.unpack_from(">HHIH", response, offset)
        offset += 10
        if offset + size > len(response):
            raise ValueError("Truncated diagnostic DNS value")
        if kind == klass == 1:
            if size != 4:
                raise ValueError("Invalid diagnostic IPv4 record")
            address = ipaddress.IPv4Address(response[offset:offset + size])
            if not address.is_global:
                raise ValueError("Non-public diagnostic DNS answer refused")
            if number < answers:
                records.setdefault(owner, {"addresses": set(), "aliases": []})["addresses"].add(str(address))
        elif kind == 5 and klass == 1:
            alias, end = read_name(response, offset)
            if end != offset + size:
                raise ValueError("Invalid diagnostic CNAME size")
            if number < answers:
                records.setdefault(owner, {"addresses": set(), "aliases": []})["aliases"].append(alias)
        offset += size
    if offset != len(response):
        raise ValueError("Invalid diagnostic DNS trailing data")
    visited = set()
    for _ in range(9):
        if host in visited:
            break
        visited.add(host)
        record = records.get(host, {"addresses": set(), "aliases": []})
        addresses, aliases = record["addresses"], record["aliases"]
        if addresses and not aliases and len(addresses) <= 16:
            return addresses
        if addresses or len(aliases) != 1:
            break
        host = aliases[0]
    raise ValueError("Diagnostic DNS answer does not match its question chain")


def exchange(query):
    question(query)
    request = urllib.request.Request(
        "https://dns.google/dns-query", data=query,
        headers={"Content-Type": "application/dns-message", "Accept": "application/dns-message",
                 "User-Agent": "cm-browser-controlled-diagnostic/1"}, method="POST")
    with urllib.request.urlopen(request, timeout=8) as stream:
        if stream.status != 200 or stream.geturl() != "https://dns.google/dns-query":
            raise ValueError("Diagnostic DNS upstream changed")
        if stream.headers.get_content_type() != "application/dns-message":
            raise ValueError("Invalid diagnostic DNS media type")
        response = stream.read(MAX_DNS + 1)
    return response, public_answers(query, response)
