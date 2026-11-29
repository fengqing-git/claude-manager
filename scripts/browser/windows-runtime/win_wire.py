"""Validate every private diagnostic request before looking up a connection."""

import base64
import ipaddress


FIELDS = {
    "resolve": {"v", "id", "op", "host"},
    "connect": {"v", "id", "op", "connection", "ip", "port"},
    "read": {"v", "id", "op", "connection", "limit"},
    "write": {"v", "id", "op", "connection", "data"},
    "close": {"v", "id", "op", "connection"},
}


def counter(value):
    return type(value) is int and 0 < value <= 0xffffffff


def validate(request):
    if (not isinstance(request, dict) or type(request.get("v")) is not int or request["v"] != 1 or
            not counter(request.get("id")) or not isinstance(request.get("op"), str) or
            request["op"] not in FIELDS or set(request) != FIELDS[request["op"]]):
        raise ValueError("Invalid private diagnostic message")
    operation = request["op"]
    if operation == "resolve":
        host = request["host"]
        if not isinstance(host, str) or not 1 <= len(host) <= 253 or not host.isascii():
            raise ValueError("Invalid private diagnostic hostname")
        return
    if not counter(request["connection"]):
        raise ValueError("Invalid private diagnostic connection")
    if operation == "connect":
        if (not isinstance(request["ip"], str) or str(ipaddress.IPv4Address(request["ip"])) != request["ip"] or
                type(request["port"]) is not int or not 0 < request["port"] <= 65535):
            raise ValueError("Invalid private diagnostic destination")
    elif operation == "read":
        if type(request["limit"]) is not int or not 0 < request["limit"] <= 16384:
            raise ValueError("Invalid private diagnostic read bound")
    elif operation == "write":
        data = request["data"]
        if not isinstance(data, str) or not 0 < len(data) <= 21848:
            raise ValueError("Invalid private diagnostic write bound")
        decoded = base64.b64decode(data, validate=True)
        if not 0 < len(decoded) <= 16384 or base64.b64encode(decoded).decode() != data:
            raise ValueError("Invalid private diagnostic base64")
