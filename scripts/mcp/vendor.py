"""Pinned upstream downloads and selective extraction; no npm or install scripts."""

import base64
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import stat
import struct
import tarfile
import tempfile
from urllib.parse import urlparse
from urllib.request import HTTPRedirectHandler, Request, build_opener
import zipfile

MAX_DOWNLOAD = 96 * 1024 * 1024
MAX_PROGRAM = 256 * 1024 * 1024
MAX_PACKAGE = 32 * 1024 * 1024
HOSTS = {"nodejs.org", "registry.npmjs.org"}


def regular(path):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise ValueError("expected a regular file without links: " + path.name)
    return info


def digest(path):
    regular(path)
    result = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def relative(name):
    if not isinstance(name, str) or not name or len(name) > 512:
        raise ValueError("invalid archive path")
    path = PurePosixPath(name)
    if (path.is_absolute() or name != path.as_posix() or "\\" in name
            or not name.isascii() or any(ord(char) < 32 for char in name)):
        raise ValueError("unsafe archive path")
    for part in path.parts:
        stem = part.split(".")[0].upper()
        if (part in {".", ".."} or part.endswith((".", " "))
                or any(char in part for char in ':<>"|?*')
                or stem in {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"}
                or len(stem) == 4 and stem[:3] in {"COM", "LPT"} and stem[3] in "123456789"):
            raise ValueError("unsafe archive component")
    return path


def upstream(url):
    parsed = urlparse(url)
    if (parsed.scheme != "https" or parsed.hostname not in HOSTS
            or parsed.port not in (None, 443) or parsed.username or parsed.password
            or parsed.query or parsed.fragment):
        raise ValueError("only pinned official HTTPS sources are allowed")
    return parsed


class OfficialRedirects(HTTPRedirectHandler):
    def redirect_request(self, request, response, code, message, headers, url):
        upstream(url)
        return super().redirect_request(request, response, code, message, headers, url)


def open_official(request):
    upstream(request.full_url)
    return build_opener(OfficialRedirects()).open(request, timeout=30)


def check_metadata(lock):
    def fetch(url):
        upstream(url)
        request = Request(url, headers={"User-Agent": "claude-manager-build"})
        with open_official(request) as response:
            upstream(response.geturl())
            data = response.read(2 * 1024 * 1024 + 1)
        if len(data) > 2 * 1024 * 1024:
            raise ValueError("official metadata exceeds size limit")
        return data

    listings = {}
    for pin in lock["node"].values():
        listing = listings.setdefault(pin["checksums_url"], None)
        if listing is None:
            listing = fetch(pin["checksums_url"]).decode("ascii")
            listings[pin["checksums_url"]] = listing
        name = Path(urlparse(pin["url"]).path).name
        expected = f"{pin['sha256']}  {name}"
        if listing.splitlines().count(expected) != 1:
            raise ValueError("Node pin differs from official SHASUMS256.txt")
    pin = lock["package"]
    metadata = json.loads(fetch(pin["metadata_url"]))
    dist = metadata.get("dist", {})
    if (metadata.get("name") != pin["name"] or metadata.get("version") != pin["version"]
            or metadata.get("license") != pin["license"] or metadata.get("dependencies", {})
            or dist.get("tarball") != pin["url"] or dist.get("integrity") != pin["integrity"]
            or dist.get("fileCount") != pin["file_count"] or dist.get("unpackedSize") != pin["unpacked_size"]):
        raise ValueError("MCP pin differs from official npm metadata")


def verified(path, pin):
    if digest(path) != pin["sha256"]:
        raise ValueError("upstream SHA-256 mismatch: " + path.name)
    if "integrity" in pin:
        value = hashlib.sha512()
        with path.open("rb") as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                value.update(chunk)
        if "sha512-" + base64.b64encode(value.digest()).decode() != pin["integrity"]:
            raise ValueError("npm integrity mismatch")


def download(pin, cache, offline=False):
    parsed = upstream(pin["url"])
    cache.mkdir(parents=True, exist_ok=True)
    if cache.is_symlink():
        raise ValueError("download cache may not be a link")
    target = cache / Path(parsed.path).name
    if target.exists() or target.is_symlink():
        verified(target, pin)
        return target
    if offline:
        raise ValueError("pinned archive is not cached: " + target.name)
    fd, temporary = tempfile.mkstemp(prefix=".download-", dir=cache)
    temporary = Path(temporary)
    try:
        request = Request(pin["url"], headers={"User-Agent": "claude-manager-build"})
        with os.fdopen(fd, "wb") as output, open_official(request) as source:
            upstream(source.geturl())
            total = 0
            while chunk := source.read(1024 * 1024):
                total += len(chunk)
                if total > MAX_DOWNLOAD:
                    raise ValueError("upstream archive exceeds download limit")
                output.write(chunk)
        verified(temporary, pin)
        try:
            os.link(temporary, target)
        except FileExistsError:
            verified(target, pin)
        return target
    finally:
        temporary.unlink(missing_ok=True)


def copy(source, target, size, limit, executable=False):
    if size < 0 or size > limit:
        raise ValueError("archive member exceeds size limit")
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("xb") as output:
        remaining = size
        while remaining:
            chunk = source.read(min(remaining, 1024 * 1024))
            if not chunk:
                raise ValueError("truncated archive member")
            output.write(chunk)
            remaining -= len(chunk)
        if source.read(1):
            raise ValueError("archive member exceeds declared size")
    target.chmod(0o755 if executable else 0o644)


def extract_package(archive, output, pin):
    count = total = 0
    names = set()
    with tarfile.open(archive) as bundle:
        for member in bundle:
            if member.isdir():
                relative(member.name.rstrip("/"))
                continue
            path = relative(member.name)
            if (not member.isfile() or path.parts[0] != "package"
                    or len(path.parts) < 2 or member.name.lower() in names):
                raise ValueError("unsafe or duplicate npm archive member")
            names.add(member.name.lower())
            count += 1
            total += member.size
            if count > 4096 or total > MAX_PACKAGE:
                raise ValueError("npm package exceeds extraction limits")
            with bundle.extractfile(member) as source:
                copy(source, output.joinpath(*path.parts[1:]), member.size, MAX_PACKAGE)
    if count != pin["file_count"] or total != pin["unpacked_size"]:
        raise ValueError("npm package inventory differs from official metadata")


def extract_node(archive, output, pin, platform):
    program = "node.exe" if platform == "windows-x64" else "node"
    selected = {pin["root"] + "/" + pin["program"]: (program, MAX_PROGRAM),
                pin["root"] + "/LICENSE": ("LICENSE.node.txt", 2 * 1024 * 1024)}
    found = set()
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as bundle:
            for member in bundle.infolist():
                if member.filename not in selected:
                    continue
                if (member.filename in found or member.is_dir()
                        or stat.S_ISLNK(member.external_attr >> 16)):
                    raise ValueError("unsafe Node archive member")
                found.add(member.filename)
                name, limit = selected[member.filename]
                with bundle.open(member) as source:
                    copy(source, output / name, member.file_size, limit, name == program)
    else:
        with tarfile.open(archive) as bundle:
            for member in bundle:
                if member.name not in selected:
                    continue
                if member.name in found or not member.isfile():
                    raise ValueError("unsafe Node archive member")
                found.add(member.name)
                name, limit = selected[member.name]
                with bundle.extractfile(member) as source:
                    copy(source, output / name, member.size, limit, name == program)
    if found != set(selected):
        raise ValueError("Node program or license is missing")
    architecture(output / program, platform)


def architecture(program, platform):
    regular(program)
    with program.open("rb") as source:
        head = source.read(64)
        if platform == "macos-arm64":
            if len(head) < 8 or struct.unpack("<II", head[:8]) != (0xFEEDFACF, 0x0100000C):
                raise ValueError("Node is not a macOS arm64 Mach-O")
        else:
            if len(head) != 64 or head[:2] != b"MZ":
                raise ValueError("Node is not a Windows PE")
            offset = struct.unpack_from("<I", head, 60)[0]
            if offset > 1024 * 1024:
                raise ValueError("invalid Node PE offset")
            source.seek(offset)
            if source.read(6) != b"PE\0\0\x64\x86":
                raise ValueError("Node is not Windows x64")
