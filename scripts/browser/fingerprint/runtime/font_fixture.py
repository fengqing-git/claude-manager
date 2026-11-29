"""Copy one explicitly selected, bounded WOFF fixture into a new private output."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path
import stat

MAX_FONT_BYTES = 1024 * 1024


def copy_font(source, output):
    if source is None:
        return {"font_fixture_sha256": None, "font_fixture_bytes": 0}
    descriptor = os.open(Path(source), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, "rb") as stream:
        before = os.fstat(stream.fileno())
        if not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or not 44 <= before.st_size <= MAX_FONT_BYTES:
            raise ValueError("One bounded ordinary WOFF font fixture is required")
        data = stream.read(MAX_FONT_BYTES + 1)
        after = os.fstat(stream.fileno())
    stamp = lambda item: (item.st_dev, item.st_ino, item.st_size, item.st_mtime_ns, item.st_ctime_ns)
    if stamp(before) != stamp(after) or len(data) != before.st_size or data[:4] not in {b"wOFF", b"wOF2"}:
        raise ValueError("The WOFF fixture changed or has an invalid header")
    path = Path(output) / "fingerprint-font.woff"
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "wb") as stream:
        stream.write(data)
    return {"font_fixture_sha256": hashlib.sha256(data).hexdigest(), "font_fixture_bytes": len(data)}
