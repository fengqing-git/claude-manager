"""Compact owned JavaScript without changing the private transport bounds."""

from functools import lru_cache
from pathlib import Path
import subprocess


@lru_cache(maxsize=12)
def compact_script(source):
    if not isinstance(source, str) or not 0 < len(source.encode()) <= 65536 or "\0" in source:
        raise ValueError("A bounded owned JavaScript source is required")
    result = subprocess.run(
        ["node", str(Path(__file__).with_name("compact_probe.mjs"))],
        input=source, text=True, capture_output=True, timeout=15, check=False,
        close_fds=True,
    )
    if result.returncode or not 0 < len(result.stdout.encode()) <= 65536:
        raise ValueError("Owned fingerprint source compaction failed")
    return result.stdout
