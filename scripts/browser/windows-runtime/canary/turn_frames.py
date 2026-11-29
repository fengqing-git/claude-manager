"""Bounded STUN authentication for a loopback-only, allocation-denying fixture."""

from __future__ import annotations

from dataclasses import dataclass
import hashlib
import hmac
import secrets
import struct
import zlib

COOKIE = 0x2112A442
MAX_FRAME = 4096
USERNAME, INTEGRITY, ERROR_CODE, REALM, NONCE, FINGERPRINT = 0x0006, 0x0008, 0x0009, 0x0014, 0x0015, 0x8028


def attribute(kind, value):
    if type(kind) is not int or not 0 <= kind <= 65535 or not isinstance(value, bytes) or len(value) > 2048:
        raise ValueError("A bounded STUN attribute is required")
    return struct.pack("!HH", kind, len(value)) + value + b"\0" * (-len(value) % 4)


def frame(kind, transaction, attributes=(), *, key=None):
    if (type(kind) is not int or not 0 <= kind < 0x4000 or
            not isinstance(transaction, bytes) or len(transaction) != 12):
        raise ValueError("A canonical STUN message identity is required")
    body = b"".join(attribute(name, value) for name, value in attributes)
    if key is not None:
        prefix = struct.pack("!HHI12s", kind, len(body) + 24, COOKIE, transaction) + body
        body += attribute(INTEGRITY, hmac.digest(key, prefix, "sha1"))
    prefix = struct.pack("!HHI12s", kind, len(body) + 8, COOKIE, transaction) + body
    result = prefix + attribute(FINGERPRINT, struct.pack("!I", zlib.crc32(prefix) ^ 0x5354554E))
    if len(result) > MAX_FRAME:
        raise ValueError("The STUN message exceeded the fixture bound")
    return result


def parse(data):
    if not isinstance(data, bytes) or not 20 <= len(data) <= MAX_FRAME:
        raise ValueError("A bounded STUN packet is required")
    kind, size, cookie, transaction = struct.unpack("!HHI12s", data[:20])
    if kind & 0xC000 or cookie != COOKIE or size % 4 or size + 20 != len(data):
        raise ValueError("A complete STUN frame is required")
    rows, offset, seen = [], 20, set()
    while offset < len(data):
        if offset + 4 > len(data) or len(rows) >= 64:
            raise ValueError("Invalid STUN attribute framing")
        name, length = struct.unpack("!HH", data[offset:offset + 4])
        end = offset + 4 + length
        padded = end + (-length % 4)
        if padded > len(data) or (name in {USERNAME, REALM, NONCE, INTEGRITY, FINGERPRINT} and name in seen):
            raise ValueError("Ambiguous STUN authentication attributes")
        rows.append((name, data[offset + 4:end], offset))
        seen.add(name)
        offset = padded
    for name, value, offset in rows:
        if name == FINGERPRINT and (len(value) != 4 or offset + 8 != len(data) or
                struct.unpack("!I", value)[0] != zlib.crc32(data[:offset]) ^ 0x5354554E):
            raise ValueError("The STUN fingerprint is invalid")
    return kind, transaction, rows


def integrity_valid(data, key):
    _, _, rows = parse(data)
    matches = [(value, offset) for name, value, offset in rows if name == INTEGRITY]
    if len(matches) != 1 or len(matches[0][0]) != 20:
        return False
    value, offset = matches[0]
    if any(name != FINGERPRINT for name, _, position in rows if position > offset):
        return False
    prefix = data[:2] + struct.pack("!H", offset + 24 - 20) + data[4:offset]
    return hmac.compare_digest(value, hmac.digest(key, prefix, "sha1"))


@dataclass(frozen=True, repr=False)
class Credentials:
    username: bytes
    password: bytes
    realm: bytes
    nonce: bytes

    @classmethod
    def fresh(cls):
        return cls(*(secrets.token_hex(16).encode() for _ in range(4)))

    @property
    def key(self):
        return hashlib.md5(b":".join((self.username, self.realm, self.password)), usedforsecurity=False).digest()

    def reply(self, data):
        kind, transaction, rows = parse(data)
        if kind != 0x0003:
            raise ValueError("Only the controlled TURN Allocate request is accepted")
        values = {name: value for name, value, _ in rows}
        if INTEGRITY not in values:
            error = b"\0\0\x04\x01" + b"Unauthenticated"
            return frame(0x0113, transaction, [(ERROR_CODE, error), (REALM, self.realm), (NONCE, self.nonce)]), False
        valid = all(hmac.compare_digest(values.get(name, b""), expected) for name, expected in (
            (USERNAME, self.username), (REALM, self.realm), (NONCE, self.nonce))) and integrity_valid(data, self.key)
        if not valid:
            raise ValueError("The private TURN canary credentials did not match")
        error = b"\0\0\x05\x08" + b"Insufficient Capacity"
        return frame(0x0113, transaction, [(ERROR_CODE, error)], key=self.key), True


def observation(data, authenticated):
    kind, _, rows = parse(data)
    redacted = bytearray(data)
    for name, value, offset in rows:
        if name in {USERNAME, NONCE, REALM, INTEGRITY, FINGERPRINT}:
            redacted[offset + 4:offset + 4 + len(value)] = b"\0" * len(value)
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(), "message_type": kind,
            "attributes": [{"type": name, "bytes": len(value)} for name, value, _ in rows],
            "authenticated": authenticated, "redacted_hex": redacted.hex()}
