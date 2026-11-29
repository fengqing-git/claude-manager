"""Parse only the exact GN target-map description requested by the exporter."""

import json
from pathlib import PureWindowsPath

CHROME_LABEL = "//chrome:chrome"
DEVICES = {"CON", "PRN", "AUX", "NUL", *[f"COM{value}" for value in range(1, 10)],
           *[f"LPT{value}" for value in range(1, 10)]}


def runtime_relative(name):
    if type(name) is not str or not name or len(name) > 1024:
        raise ValueError("A bounded relative runtime artifact path is required")
    path = PureWindowsPath(name)
    if path.root or path.drive or not path.parts or ".." in path.parts:
        raise ValueError("Runtime data must remain inside the owned build output")
    for part in path.parts:
        if (part.rstrip(" .") != part or ":" in part or any(ord(value) < 32 for value in part)
                or part.split(".")[0].upper() in DEVICES):
            raise ValueError("Ambiguous Windows runtime artifact path")
    return path


def unique_object(pairs):
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError("Repeated GN description key")
        result[name] = value
    return result


def reject_constant(value):
    raise ValueError("Non-finite JSON in GN description")


def parse_description(data, expected_label=CHROME_LABEL):
    if not isinstance(data, bytes) or len(data) > 1024 * 1024:
        raise ValueError("A bounded raw GN JSON description is required")
    payload = json.loads(data.decode("utf-8", errors="strict"), object_pairs_hook=unique_object,
                         parse_constant=reject_constant)
    if not isinstance(payload, dict) or set(payload) != {expected_label}:
        raise ValueError("GN must describe exactly the requested target label")
    target = payload[expected_label]
    if not isinstance(target, dict) or set(target) != {"runtime_deps"}:
        raise ValueError("GN must return only the requested runtime_deps property")
    names = target["runtime_deps"]
    if not isinstance(names, list) or not 1 <= len(names) <= 4096 or any(type(name) is not str for name in names):
        raise ValueError("Expected a bounded GN runtime dependency list")
    return names
