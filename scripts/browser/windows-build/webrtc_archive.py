"""Download the exact locked official Windows source object with a combined owned-root budget."""

from __future__ import annotations

import base64
import hashlib
import json
import time
import urllib.request

from archive_workspace import owned_workspace
from pins import archive_rule
from prepare_support import checked_path


def main():
    previous, root, guard = owned_workspace()
    rule = archive_rule()
    locked = rule["archive"]
    filename, generation, size = locked["filename"], locked["generation"], locked["bytes"]
    destination = checked_path(root / "r/target/browser-engine/source-archives")
    destination.mkdir(exist_ok=True)
    target = destination / filename
    partial = destination / (filename + ".partial")
    if target.exists() or partial.exists():
        raise ValueError("Preserve existing source archive data")
    guard()
    metadata_url = ("https://storage.googleapis.com/storage/v1/b/chromium-browser-official/o/"
                    + filename + "?generation=" + generation)
    with urllib.request.urlopen(metadata_url, timeout=30) as incoming:
        raw = incoming.read(65537)
    if len(raw) > 65536:
        raise ValueError("Oversized official source metadata")
    metadata = json.loads(raw)
    if (metadata.get("generation") != generation or metadata.get("size") != str(size)
            or metadata.get("md5Hash") != locked["md5_base64"] or metadata.get("name") != filename):
        raise ValueError("Official source object metadata differs from the archive lock")
    report = {"version": rule["chromium_version"], "git_revision_expected": rule["source_revision"],
              "url": locked["url"], "generation": generation, "bytes": size,
              "md5_base64": locked["md5_base64"], "download_complete": False, "received_bytes": 0,
              "git_revision_verified": False}
    state = root / "webrtc-archive-state.json"
    sha = hashlib.sha256()
    md5 = hashlib.md5(usedforsecurity=False)
    last = 0
    try:
        with urllib.request.urlopen(locked["url"], timeout=60) as incoming, partial.open("xb") as output:
            if int(incoming.headers["Content-Length"]) != size or incoming.headers.get("x-goog-generation") != generation:
                raise ValueError("Official source response differs from its locked generation")
            for chunk in iter(lambda: incoming.read(1024 * 1024), b""):
                report["received_bytes"] += len(chunk)
                if report["received_bytes"] > size:
                    raise ValueError("Official source object exceeded its locked size")
                output.write(chunk)
                sha.update(chunk)
                md5.update(chunk)
                if time.monotonic() - last >= 30:
                    report["space"] = guard()
                    state.write_text(json.dumps(report, indent=2))
                    last = time.monotonic()
        if (report["received_bytes"] != size or base64.b64encode(md5.digest()).decode() != locked["md5_base64"]
                or sha.hexdigest() != locked["sha256"]):
            raise ValueError("Official source bytes differ from the archive lock")
        partial.rename(target)
        report["sha256"] = sha.hexdigest()
        report["download_complete"] = True
        target.with_suffix(target.suffix + ".json").write_text(json.dumps(report, indent=2))
    finally:
        state.write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
