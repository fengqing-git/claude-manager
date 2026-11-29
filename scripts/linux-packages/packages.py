#!/usr/bin/env python3
"""The Debian packages Claude Manager ships so a new account's first-time setup needs no
download from Debian (git and ncurses-term with what the base images lack).

  pin     resolve the closure from signed Debian indexes and write <arch>.json
  fetch   download the pinned .debs into a cache, verify them, keep their copyright files
  verify  check a folder holds exactly the pinned files
  stage   fetch if needed, then copy a verified set into an app bundle or runtime stage

Every .deb is checked by size and SHA-256 against the lock; nothing else is trusted.
"""

import argparse
import datetime
import email.utils
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile
import urllib.error
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parent))
import debian  # noqa: E402

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ARCHES = ("arm64", "amd64")
REQUESTED = ("git", "ncurses-term")
DEFAULT_IMAGE = "20261021-2638"
PACKAGE_LIMIT = 64 * 1024 * 1024
TOTAL_LIMIT = 96 * 1024 * 1024
SNAPSHOT = "https://snapshot.debian.org/archive"
USER_AGENT = "claude-manager-dev"


def lock_path(arch):
    return HERE / (arch + ".json")


def load_lock(arch):
    lock = json.loads(lock_path(arch).read_text())
    if lock.get("version") != 1 or lock.get("arch") != arch or lock.get("release") != "trixie":
        raise ValueError("unexpected lock " + str(lock_path(arch)))
    names = set()
    total = 0
    for package in lock["packages"]:
        name = package["file"]
        if (not debian.FILE_NAME.fullmatch(name) or name in names
                or name != debian.pool_file_name(package["package"], package["version"], package["architecture"])
                or package["architecture"] not in (arch, "all")
                or not 0 < package["size"] <= PACKAGE_LIMIT
                or len(package["sha256"]) != 64
                or not package["url"].startswith("https://deb.debian.org/")
                or not package["url"].endswith("/" + name)):
            raise ValueError("invalid pinned package: " + name)
        names.add(name)
        total += package["size"]
    if not lock["packages"] or total > TOTAL_LIMIT:
        raise ValueError("pinned packages exceed their limit")
    return lock


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def is_pinned_file(path, package):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    return (stat.S_ISREG(info.st_mode) and info.st_size == package["size"]
            and digest(path) == package["sha256"])


def snapshot_urls(lock, package):
    """snapshot.debian.org keeps what the pool drops after a point release or a newer DSA."""
    index = next((item for item in lock["indexes"] if item["suite"] == package["suite"]), None)
    if index is None:
        return
    published = email.utils.parsedate_to_datetime(index["date"])
    archive = index["archive"]
    pool = package["url"].split("/" + archive + "/", 1)[1]
    for delay in (6, 24, 72):
        moment = (published + datetime.timedelta(hours=delay)).astimezone(datetime.timezone.utc)
        yield "{}/{}/{}/{}".format(SNAPSHOT, archive, moment.strftime("%Y%m%dT%H%M%SZ"), pool)


def sources(lock, package):
    yield package["url"]
    yield from snapshot_urls(lock, package)


def download(url, destination, size):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=120) as response, destination.open("wb") as output:
        if not response.geturl().startswith("https://"):
            raise ValueError("refusing a non-https redirect for " + url)
        received = 0
        for chunk in iter(lambda: response.read(1024 * 1024), b""):
            received += len(chunk)
            if received > size:
                raise ValueError("more bytes than pinned from " + url)
            output.write(chunk)


def fetch_one(lock, package, cache):
    target = cache / package["file"]
    if is_pinned_file(target, package):
        return
    if target.is_symlink() or (target.exists() and not target.is_file()):
        raise ValueError("refusing a non-regular cache entry: " + str(target))
    for url in sources(lock, package):
        partial = cache / (package["file"] + ".partial")
        try:
            download(url, partial, package["size"])
        except (urllib.error.URLError, OSError, ValueError) as error:
            print("  {}: {}".format(url, error), file=sys.stderr)
            partial.unlink(missing_ok=True)
            continue
        if is_pinned_file(partial, package):
            os.replace(partial, target)
            return
        partial.unlink(missing_ok=True)
        print("  {}: size or SHA-256 differs from the pin".format(url), file=sys.stderr)
    raise ValueError("no source served the pinned " + package["file"])


def copyright_files(lock, cache):
    """Each package's copyright text, unchanged. A package whose documentation folder links
    to a sibling's must depend on it (Debian policy 12.5), so that text is installed too."""
    texts = {}
    for package in lock["packages"]:
        data = (cache / package["file"]).read_bytes()
        fields, text, link = debian.control_and_copyright(data)
        if (fields.get("Package"), fields.get("Version"), fields.get("Architecture")) != (
                package["package"], package["version"], package["architecture"]):
            raise ValueError("control fields differ from the pin: " + package["file"])
        depends = {alternative[0] for group in debian.relations(fields.get("Depends", "")) for alternative in group}
        if text is not None:
            texts[package["package"]] = text
        elif not link or "/" in link or link not in depends:
            raise ValueError("no copyright file in " + package["file"])
    return texts


def fetch(arch, cache):
    lock = load_lock(arch)
    cache.mkdir(parents=True, exist_ok=True)
    for package in lock["packages"]:
        fetch_one(lock, package, cache)
    texts = copyright_files(lock, cache)
    notices = cache / "copyright"
    notices.mkdir(exist_ok=True)
    for name, text in texts.items():
        (notices / name).write_bytes(text)
    return lock, texts


def expected_files(lock, texts):
    files = {package["file"] for package in lock["packages"]}
    files.update("copyright/" + name for name in texts)
    return files


def verify(arch, directory):
    lock = load_lock(arch)
    present = set()
    for path in directory.rglob("*"):
        if path.is_symlink():
            raise ValueError("unexpected link: " + str(path))
        if path.is_file():
            present.add(path.relative_to(directory).as_posix())
    for package in lock["packages"]:
        if not is_pinned_file(directory / package["file"], package):
            raise ValueError("missing or different: " + package["file"])
    texts = copyright_files(lock, directory)
    for name, text in texts.items():
        if (directory / "copyright" / name).read_bytes() != text:
            raise ValueError("copyright file differs: " + name)
    extra = present - expected_files(lock, texts)
    if extra:
        raise ValueError("unexpected files: " + ", ".join(sorted(extra)))
    return lock


def stage(arch, cache, output):
    lock, texts = fetch(arch, cache)
    if output.is_symlink():
        raise ValueError("refusing a link at " + str(output))
    output.parent.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="." + output.name + "-", dir=output.parent))
    try:
        (work / "copyright").mkdir()
        for package in lock["packages"]:
            shutil.copyfile(cache / package["file"], work / package["file"])
        for name, text in texts.items():
            (work / "copyright" / name).write_bytes(text)
        verify(arch, work)
        os.chmod(work, 0o755)
        retired = None
        if output.exists():
            retired = output.with_name("." + output.name + "-retired")
            shutil.rmtree(retired, ignore_errors=True)
            os.replace(output, retired)
        os.replace(work, output)
        if retired:
            shutil.rmtree(retired)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return lock


def size_report(lock):
    return {"packages": len(lock["packages"]), "bytes": sum(package["size"] for package in lock["packages"])}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    pin_command = commands.add_parser("pin")
    pin_command.add_argument("--arch", choices=ARCHES, required=True)
    pin_command.add_argument("--image", default=DEFAULT_IMAGE, help="base image version, YYYYMMDD-N")
    for name in ("fetch", "verify", "stage"):
        command = commands.add_parser(name)
        command.add_argument("--arch", choices=ARCHES, required=True)
        command.add_argument("--cache", type=Path, help="download cache (default target/linux-packages/<arch>)")
        if name != "fetch":
            command.add_argument("directory" if name == "verify" else "--output", type=Path,
                                 **({} if name == "verify" else {"required": True}))
    args = parser.parse_args()
    cache = (args.cache or ROOT / "target/linux-packages" / args.arch) if args.command != "pin" else None
    if args.command == "pin":
        import resolve
        lock = resolve.pin(args.arch, args.image, REQUESTED)
        lock_path(args.arch).write_text(json.dumps(lock, indent=2) + "\n")
    elif args.command == "fetch":
        lock, _ = fetch(args.arch, cache)
    elif args.command == "verify":
        lock = verify(args.arch, args.directory)
    else:
        lock = stage(args.arch, cache, args.output)
    print(json.dumps({"arch": args.arch, "command": args.command, **size_report(lock)}))


if __name__ == "__main__":
    main()
