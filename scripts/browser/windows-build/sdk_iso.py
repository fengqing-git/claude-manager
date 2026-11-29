"""Download the exact official SDK image into the private guarded workspace."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import time
import urllib.request

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, require_space

URL = "https://download.microsoft.com/download/78b533c3-6724-4e28-a984-b9fa93265781/28000.2270.260609-1642.br_release_svc_im_WindowsSDK.iso"
BYTES = 1178042368
ETAG = '"0xA9F035357F074843DAE3F3DABE688DB3C1C79DD7BE3BB709D889575A0E3C9B26"'


def main():
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign SDK image workspace")
    policy = SpacePolicy()
    require_space(root, policy)
    partial = root / "windows-sdk-28000.2270.iso.partial"
    target = root / "windows-sdk-28000.2270.iso"
    if partial.exists() or target.exists():
        raise RuntimeError("SDK image output already exists; preserve it for review")
    report = {"url": URL, "bytes": BYTES, "etag": ETAG, "download_complete": False,
              "installer_executed": False, "image_mounted": False, "received_bytes": 0}
    digest = hashlib.sha256()
    last = 0
    try:
        with urllib.request.urlopen(URL, timeout=60) as incoming, partial.open("xb") as output:
            if incoming.headers.get("ETag") != ETAG or int(incoming.headers["Content-Length"]) != BYTES:
                raise RuntimeError("Official SDK image metadata changed")
            for chunk in iter(lambda: incoming.read(256 * 1024), b""):
                report["received_bytes"] += len(chunk)
                if report["received_bytes"] > BYTES:
                    raise RuntimeError("SDK image exceeded its expected size")
                digest.update(chunk)
                output.write(chunk)
                if time.monotonic() - last >= 2:
                    report["space"] = require_space(root, policy)
                    (root / "sdk-image-state.json").write_text(json.dumps(report, indent=2))
                    last = time.monotonic()
        if report["received_bytes"] != BYTES:
            raise RuntimeError("SDK image download is incomplete")
        partial.rename(target)
        report["download_complete"] = True
        report["sha256_observed"] = digest.hexdigest()
    finally:
        (root / "sdk-image-state.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
