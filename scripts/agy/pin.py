"""The release the app goes with, as `release.rs` has it: the only place in the app that says so."""

from collections import namedtuple
from pathlib import Path
import re

REPO = Path(__file__).resolve().parent.parent.parent
RELEASE = REPO / "crates/cm-instance/src/agy/release.rs"

VERSION = re.compile(r'pub\(crate\) const VERSION: &str = "([^"]+)";')
DOWNLOADS = re.compile(r'pub\(super\) const DOWNLOADS: &str =\s+"([^"]+)";')
UNPACKED = re.compile(r"pub\(super\) const UNPACKED_BYTES: u64 = ([\d_]+);")
PACKAGE = re.compile(
    r'Package \{\s+machine: "([^"]+)",\s+path: "([^"]+)",\s+bytes: ([\d_]+),\s+sha512: "([0-9a-f]{128})",\s+\}'
)

Package = namedtuple("Package", "machine path bytes sha512")
Release = namedtuple("Release", "version downloads unpacked packages")


def _one(pattern, text):
    found = pattern.findall(text)
    if len(found) != 1:
        raise SystemExit(f"release.rs is written in another way: {len(found)} places for {pattern.pattern}")
    return found[0]


def read(text=None):
    text = RELEASE.read_text(encoding="utf-8") if text is None else text
    packages = [Package(machine, path, int(size), sha512) for machine, path, size, sha512 in PACKAGE.findall(text)]
    if not packages:
        raise SystemExit("release.rs is written in another way: it has no packages")
    return Release(_one(VERSION, text), _one(DOWNLOADS, text), int(_one(UNPACKED, text)), packages)


if __name__ == "__main__":
    print(f"agy {read().version} is Google's: each account's Linux downloads it from Google, and no release carries it.")
