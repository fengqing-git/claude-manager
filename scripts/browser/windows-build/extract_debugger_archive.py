"""Read two fixed members using the host's existing 7-Zip, without mounting the SDK image."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess

from deploy import HERE

IMAGE_SHA256_OBSERVED = "1e0cbe0e5fce95c4a29f12c2e9cadf088a22acf38d0cc23f54f06985214712d3"
MSI_NAME = "Installers/X64 Debuggers And Tools-x64_en-us.msi"
CABINET = "e8bc712abeffd7c9711ee3f55d4aa99b.cab"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    arguments = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", arguments.run_id):
        raise ValueError("Invalid workspace ID")
    root = HERE / ".build" / arguments.run_id
    for path in (root, *root.parents):
        if path.is_symlink():
            raise ValueError("Linked extraction workspace refused")
    image = root / "windows-sdk-28000.2270.iso"
    if image.is_symlink() or image.stat().st_size != 1178042368:
        raise ValueError("Complete exact SDK image required")
    digest = hashlib.sha256()
    with image.open("rb") as incoming:
        for chunk in iter(lambda: incoming.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != IMAGE_SHA256_OBSERVED:
        raise ValueError("SDK image differs from the independently matching official downloads")
    seven_zip = shutil.which("7zz")
    if not seven_zip:
        raise RuntimeError("An existing 7zz executable is required")
    destination = root / "sdk-debugger-extraction"
    destination.mkdir()
    log = destination / "extraction.log"
    with log.open("xb") as output:
        subprocess.run([seven_zip, "x", "-y", str(image), "-o" + str(destination), MSI_NAME],
                       stdout=output, stderr=subprocess.STDOUT, timeout=60, check=True)
        msi = destination / MSI_NAME
        if msi.is_symlink() or msi.stat().st_size != 45678592:
            raise ValueError("SDK image member differs from the selected MSI")
        subprocess.run([seven_zip, "x", "-y", str(msi), "-o" + str(destination), CABINET],
                       stdout=output, stderr=subprocess.STDOUT, timeout=30, check=True)
    cabinet = destination / CABINET
    if cabinet.is_symlink() or cabinet.stat().st_size != 2478034:
        raise ValueError("SDK MSI member differs from the selected cabinet")
    report = {"image_sha256_observed": digest.hexdigest(), "vendor_checksum_claimed": False,
              "image_mounted": False, "installer_executed": False, "members": {}}
    for path in (msi, cabinet):
        report["members"][str(path.relative_to(destination))] = {
            "bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
    (destination / "receipt.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
