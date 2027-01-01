"""Google's package of the release the app goes with. It is never in the repository, and nothing of it
is believed before its checksum is the one in `release.rs`; the program only ever runs in the box."""

import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile

import pin

# What Google calls the one file in its package.
MEMBER = "antigravity"
PROGRAM = "agy"


def digest_of(path):
    value = hashlib.sha512()
    with path.open("rb") as file:
        for data in iter(lambda: file.read(1024 * 1024), b""):
            value.update(data)
    return value.hexdigest()


def download(package, downloads, target):
    """The package at `target`, going on where an earlier try stopped."""
    if target.is_file() and target.stat().st_size == package.bytes and digest_of(target) == package.sha512:
        return target
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_name(f"{target.name}.partial")
    if partial.is_file() and partial.stat().st_size >= package.bytes:
        partial.unlink()
    secure = downloads.partition("://")[0]
    words = ["curl", "-fsSL", "--proto", f"={secure}", "--proto-redir", f"={secure}", "--retry", "5", "-C", "-"]
    done = subprocess.run([*words, "-o", str(partial), f"{downloads}/{package.path}"]).returncode
    if done:
        raise SystemExit(f"{package.path} does not come: curl ended with {done}")
    if digest_of(partial) != package.sha512:
        partial.unlink()
        raise SystemExit(f"{package.path} is not the one release.rs describes: the SHA-512 differs")
    partial.replace(target)
    return target


def unpack(archive, place):
    """The package as a folder of its own, which only has its name once all of it is there."""
    began = place.with_name(f"{place.name}.partial")
    for old in (began, place):
        if old.exists():
            shutil.rmtree(old)
    began.mkdir(parents=True)
    with tarfile.open(archive) as tar:
        members = tar.getmembers()
        if [member.name for member in members] != [MEMBER] or not members[0].isfile():
            raise SystemExit(f"{archive.name} is made in another way: {[member.name for member in members][:5]}")
        with tar.extractfile(members[0]) as source, (began / PROGRAM).open("wb") as file:
            shutil.copyfileobj(source, file, 1024 * 1024)
    (began / PROGRAM).chmod(0o755)
    began.rename(place)
    return place


def default_cache():
    target = os.environ.get("CARGO_TARGET_DIR")
    return (Path(target) if target else pin.REPO / "target") / "agy"


def machine():
    return {"arm64": "aarch64", "amd64": "x86_64"}.get(platform.machine(), platform.machine())


def package_of(release, cache):
    """The package for this machine, downloaded unless it is there already."""
    package = next((one for one in release.packages if one.machine == machine()), None)
    if package is None:
        raise SystemExit(f"there is no agy for {machine()}")
    return download(package, release.downloads, cache / release.version / Path(package.path).name)


def place_of(release, cache):
    """The unpacked package for this machine."""
    place = cache / release.version / "unpacked"
    return place if place.exists() else unpack(package_of(release, cache), place)
