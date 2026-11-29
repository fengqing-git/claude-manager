"""Check real IndexedDB and CacheStorage with identical keys across profiles."""

import json
from pathlib import Path
import re


def expected_owner(account, phase):
    if (not isinstance(account, str) or not re.fullmatch(r"[0-9a-f]{32}", account)
            or type(phase) is not int or phase not in (1, 2)):
        raise ValueError("Dedicated storage identity and phase required")
    return None if phase == 1 else account


def storage_expression(account, phase):
    expected = expected_owner(account, phase)
    source = Path(__file__).with_suffix(".js").read_text()
    if (source.count("__CM_STORAGE_OWNER__") != 1 or
            source.count("__CM_STORAGE_EXPECTED__") != 1):
        raise ValueError("Unexpected dedicated storage script")
    return source.replace("__CM_STORAGE_OWNER__", json.dumps(account)).replace(
        "__CM_STORAGE_EXPECTED__", json.dumps(expected))


def validate_storage(result, account, phase):
    expected = expected_owner(account, phase)
    if type(result) is not dict or set(result) != {"before", "after", "written"}:
        raise ValueError("Incomplete site-storage observation")
    if result["before"] != {"indexeddb": expected, "cache_storage": expected}:
        raise ValueError("IndexedDB or CacheStorage was shared or not preserved")
    if (result["written"] is not True or
            result["after"] != {"indexeddb": account, "cache_storage": account}):
        raise ValueError("IndexedDB or CacheStorage did not persist its own value")
