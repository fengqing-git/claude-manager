"""Assembles the complete corresponding source of the QEMU programs in Claude Manager's releases
into one archive: QEMU and every library and subproject linked into it, at the commits the build
locks pin, the official QEMU source release the Windows data files come from, and the build
scripts, locks, device list and patches, with a README that maps them to the shipped files.

Python's standard library and curl only. Every download is checked against a pinned SHA-256:
the wrap files of glib pin pcre2's, and qemu-source-lock.json (next to this script) pins those of
the archives of git commits and of the official release, recorded once by `pin`. The build
scripts never read that lock, so pinning does not make them rebuild QEMU.

    python3 -I qemu_source.py pin                     after a QEMU lock changes (needs network)
    python3 -I qemu_source.py fetch                   downloads and verifies what is not cached
    python3 -I qemu_source.py build --output <file>   reuses the archive cached under target/
    python3 -I qemu_source.py verify <archive>

licenses.py reads the license files of QEMU and of what is linked into it from the same cache.

docs/release.md describes where the archive goes.
"""

import argparse
import configparser
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOCK = "scripts/release/qemu-source-lock.json"
MAC_LOCK = "scripts/macos/qemu-lock.json"
WINDOWS_LOCK = "scripts/windows/qemu-build-lock.json"
WINDOWS_STOCK = "scripts/windows/qemu-source-lock.json"
TOP = "qemu-source"
# Fixed times, owners and modes make the same inputs give the same bytes.
MTIME = 1767225600  # 2026-01-01T00:00:00Z
ASSET_LIMIT = 2 << 30
# What the two build scripts read from the repository, at the same paths in the archive.
REPOSITORY_FILES = (
    "scripts/macos/build-qemu.sh", MAC_LOCK, "scripts/macos/qemu-devices.mak",
    "scripts/macos/check-macos-binary.py", "macos/qemu.entitlements",
    "apps/desktop/src-tauri/tauri.conf.json",
    "scripts/windows/build-qemu.sh", WINDOWS_LOCK, WINDOWS_STOCK,
    "apps/desktop/src-tauri/icons/icon.ico", LOCK,
)
PATCH_FOLDERS = ("scripts/macos/qemu-patches", "scripts/windows/qemu-patches")


class Failure(Exception):
    pass


def say(text):
    print(text, file=sys.stderr, flush=True)


def load(root, relative):
    try:
        return json.loads((root / relative).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise Failure(f"{relative} is not readable JSON: {error}")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def plain_git(url):
    return re.sub(r"(\.git)?/*$", "", url.strip())


def archive_url(git, commit):
    """Where the forge serves the tree of `commit` as a .tar.gz."""
    match = re.fullmatch(r"https://(github\.com|gitlab\.[a-z.]+)/([\w.-]+(?:/[\w.-]+)+)", plain_git(git))
    if not match or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise Failure(f"no archive address for {git} at {commit}")
    host, path = match.groups()
    if host == "github.com":
        return f"https://github.com/{path}/archive/{commit}.tar.gz"
    return f"https://{host}/{path}/-/archive/{commit}/{path.rsplit('/', 1)[1]}-{commit}.tar.gz"


# ---- what the builds use ----


def locked_components(root):
    """(name, git, commit) of every source the build locks fetch by commit."""
    found = []
    for relative, names in ((MAC_LOCK, ("qemu", "glib")), (WINDOWS_LOCK, ("qemu", "glib", "pixman", "zlib", "libffi"))):
        lock = load(root, relative)
        for name in names:
            entry = lock.get(name) or {}
            if not isinstance(entry.get("git"), str) or not re.fullmatch(r"[0-9a-f]{40}", str(entry.get("commit"))):
                raise Failure(f"{relative} has no git commit for {name}")
            item = (name, plain_git(entry["git"]), entry["commit"])
            if item not in found:
                found.append(item)
    return found


def read_member(archive, suffix):
    """The text of the one member of a .tar.gz whose path, below its top folder, is `suffix`."""
    with tarfile.open(archive, "r:gz") as stream:
        for member in stream:
            parts = member.name.split("/", 1)
            if len(parts) == 2 and parts[1] == suffix and member.isfile():
                return stream.extractfile(member).read().decode("utf-8")
    raise Failure(f"{archive.name} has no {suffix}")


def wrap(archive, name):
    parser = configparser.ConfigParser(interpolation=None)
    parser.read_string(read_member(archive, f"subprojects/{name}.wrap"))
    for section in ("wrap-git", "wrap-file"):
        if parser.has_section(section):
            return section, dict(parser[section])
    raise Failure(f"{archive.name}'s {name}.wrap is neither a git nor a file wrap")


def git_wrap(archive, name):
    kind, values = wrap(archive, name)
    if kind != "wrap-git" or not re.fullmatch(r"[0-9a-f]{40}", values.get("revision", "")):
        raise Failure(f"{archive.name}'s {name}.wrap does not pin a commit")
    return plain_git(values["url"]), values["revision"]


def qemu_subprojects(qemu):
    """QEMU's subprojects the builds use, at the commits its wraps pin: the device tree library
    (linked in) and the key code tables (generated into the program)."""
    return [(name, *git_wrap(qemu, name)) for name in ("dtc", "keycodemapdb")]


def glib_subprojects(glib):
    """glib's proxy-libintl wrap and gvdb submodule (the same commit as gvdb.wrap; its relative
    URL resolves to GitHub's mirror, as the builds fetch glib from there). libffi is in the
    Windows lock, pcre2 is a file wrap."""
    return [("proxy-libintl", *git_wrap(glib, "proxy-libintl")),
            ("gvdb", "https://github.com/GNOME/gvdb", git_wrap(glib, "gvdb")[1])]


def pcre2_files(glib):
    """pcre2's source and Meson's build files for it, pinned by glib's pcre2.wrap."""
    kind, values = wrap(glib, "pcre2")
    if kind != "wrap-file":
        raise Failure("glib's pcre2.wrap is not a file wrap")
    return [(values["source_filename"], values["source_url"], values["source_hash"]),
            (values["patch_filename"], values["patch_url"], values["patch_hash"])]


# ---- downloads ----


def download(url, path, digest, offline=False):
    """`url` at `path`, verified against `digest`; a cached copy is checked and reused. Offline,
    a file missing from the cache, or not the pinned one, fails instead."""
    if path.is_file():
        if sha256(path) == digest:
            return path
        if offline:
            raise Failure(f"{path} is not the pinned {path.name}; run qemu_source.py fetch")
        path.unlink()
    if offline:
        raise Failure(f"{path} is missing; run qemu_source.py fetch")
    path.parent.mkdir(parents=True, exist_ok=True)
    partial = path.with_name(path.name + ".part")
    say(f"Downloading {url}")
    result = subprocess.run(["curl", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
                             "--max-time", "1800", "-o", str(partial), "--", url])
    if result.returncode != 0:
        partial.unlink(missing_ok=True)
        raise Failure(f"could not download {url}")
    found = sha256(partial)
    if digest is not None and found != digest:
        partial.unlink()
        raise Failure(f"{url} has the SHA-256 {found}, not the pinned {digest}")
    os.replace(partial, path)
    return path


def pinned(lock, name, git, commit):
    for entry in lock.get("archives", []):
        if entry.get("git") == git and entry.get("commit") == commit:
            return entry
    raise Failure(f"no archive of {name} ({git} at {commit}) is pinned in {LOCK}; run qemu_source.py pin")


def sources(root, cache, offline=False):
    """Every upstream file the archive carries, downloaded and verified: sorted
    [(file name, path, what)], `what` being the component's name, pcre2-patch or release.
    `offline` takes them from the cache only."""
    lock = load(root, LOCK)
    downloads = cache / "downloads"
    found = {}

    def fetch(name, git, commit):
        entry = pinned(lock, name, git, commit)
        file = f"{name}-{commit}.tar.gz"
        if file not in found:
            found[file] = (download(entry["url"], downloads / file, entry["sha256"], offline), name)
        return found[file][0]

    components = locked_components(root)
    for name, git, commit in components:
        fetch(name, git, commit)
    for name, git, commit in components:
        if name == "qemu":
            for item in qemu_subprojects(fetch(name, git, commit)):
                fetch(*item)
        elif name == "glib":
            glib = fetch(name, git, commit)
            for item in glib_subprojects(glib):
                fetch(*item)
            for what, (file, url, digest) in zip(("pcre2", "pcre2-patch"), pcre2_files(glib)):
                found[file] = (download(url, downloads / file, digest, offline), what)
    release = lock.get("release") or {}
    stock = load(root, WINDOWS_STOCK).get("version")
    if release.get("version") != stock:
        raise Failure(f"{LOCK} pins the QEMU {release.get('version')} release, not {stock}; run qemu_source.py pin")
    file = release["url"].rsplit("/", 1)[1]
    found[file] = (download(release["url"], downloads / file, release["sha256"], offline), "release")
    return sorted((file, path, what) for file, (path, what) in found.items())


# ---- pinning ----


def remote_commit(git, reference):
    result = subprocess.run(["git", "ls-remote", git, reference], capture_output=True, text=True)
    commits = {line.split()[0] for line in result.stdout.splitlines() if line.strip()}
    if result.returncode != 0 or len(commits) != 1:
        raise Failure(f"could not read {reference} of {git}")
    return commits.pop()


def gitlink(git, commit, path):
    """The commit a submodule of `git` at `commit` points to, read with a tree-only fetch."""
    with tempfile.TemporaryDirectory() as work:
        for command in (["init", "-q"], ["remote", "add", "origin", git],
                        ["fetch", "-q", "--depth", "1", "--filter=tree:0", "origin", commit]):
            subprocess.run(["git", "-C", work, *command], check=True)
        line = subprocess.run(["git", "-C", work, "ls-tree", commit, path], check=True,
                              capture_output=True, text=True).stdout.split()
    if len(line) < 3 or line[0] != "160000":
        raise Failure(f"{path} is not a submodule of {git} at {commit}")
    return line[2]


def pin(root, cache):
    """Records the SHA-256 of every archive a git commit stands for, computed now, in LOCK."""
    downloads = cache / "downloads"
    archives = []

    def record(name, git, commit):
        if any(entry["git"] == git and entry["commit"] == commit for entry in archives):
            return downloads / f"{name}-{commit}.tar.gz"
        url = archive_url(git, commit)
        path = download(url, downloads / f"{name}-{commit}.tar.gz", None)
        archives.append({"name": name, "git": git, "commit": commit, "url": url, "sha256": sha256(path)})
        return path

    for name, git, commit in locked_components(root):
        path = record(name, git, commit)
        if name == "qemu":
            needed = qemu_subprojects(path)
        elif name == "glib":
            needed = glib_subprojects(path)
            if gitlink(git, commit, "subprojects/gvdb") != needed[1][2]:
                raise Failure("glib's gvdb submodule and gvdb.wrap name different commits")
        else:
            needed = []
        for item in needed:
            if not any(entry["git"] == item[1] and entry["commit"] == item[2] for entry in archives):
                record(*item)
    version = load(root, WINDOWS_STOCK)["version"]
    url = f"https://download.qemu.org/qemu-{version}.tar.xz"
    path = download(url, downloads / url.rsplit("/", 1)[1], None)
    libffi = load(root, WINDOWS_LOCK)["libffi"]
    lock = {
        "archives": sorted(archives, key=lambda item: (item["name"], item["commit"])),
        "release": {"version": version, "url": url, "sha256": sha256(path)},
        # The macOS build takes libffi from glib's libffi.wrap, which follows a branch.
        "libffi_branch": {"git": plain_git(libffi["git"]), "branch": "meson",
                          "commit": remote_commit(libffi["git"], "refs/heads/meson"),
                          "checked": date.today().isoformat()},
    }
    (root / LOCK).write_text(json.dumps(lock, indent=2) + "\n", encoding="utf-8")
    say(f"Pinned {len(archives)} archives and the QEMU {version} release in {LOCK}")


# ---- the archive ----


def repository_files(root):
    files = list(REPOSITORY_FILES)
    for folder in PATCH_FOLDERS:
        files += [f"{folder}/{path.name}" for path in sorted((root / folder).iterdir()) if path.is_file()]
    for relative in files:
        path = root / relative
        if path.is_symlink() or not path.is_file():
            raise Failure(f"{relative} is missing")
    return sorted(files)


def cache_key(root):
    digest = hashlib.sha256(Path(__file__).read_bytes())
    for relative in repository_files(root):
        digest.update(f"\0{relative}\0".encode())
        digest.update((root / relative).read_bytes())
    return digest.hexdigest()


def readme(root, found):
    mac, windows, lock = load(root, MAC_LOCK), load(root, WINDOWS_LOCK), load(root, LOCK)
    for name in ("qemu", "glib"):
        if (mac[name]["git"], mac[name]["commit"]) != (windows[name]["git"], windows[name]["commit"]):
            raise Failure(f"the macOS and Windows locks pin different {name} commits, "
                          "which the README in qemu_source.py does not describe")
    names = {what: file for file, _, what in found}
    libffi = lock["libffi_branch"]
    toolchain = windows["toolchain"]
    release = names["release"]
    pcre2 = [names["pcre2"], names["pcre2-patch"]]
    return f"""Claude Manager: the source of the QEMU it ships
===============================================

Claude Manager runs each account's Linux in QEMU, installed as the program cm-sandbox. This
archive holds the complete corresponding source of those QEMU programs: QEMU (GNU General Public
License version 2), the libraries and subprojects built into them (glib and proxy-libintl under
the GNU Lesser General Public License version 2.1 or later; pixman, libffi, pcre2, zlib, dtc's
libfdt and gvdb under the licenses in their sources), and the scripts, locks, device list and
patches the builds use. Every release carries this archive; it changes only with them.

  sources/          the upstream sources, exactly as downloaded; their SHA-256 are in
                    SHA256SUMS and claude-manager/{LOCK}
  claude-manager/   the build files, at their paths in Claude Manager's repository

macOS: Claude Manager.app/Contents/MacOS/cm-sandbox
  Built by claude-manager/scripts/macos/build-qemu.sh from the commits in
  claude-manager/{MAC_LOCK}:

  sources/{names['qemu']}
      QEMU {mac['qemu']['version']} ({mac['qemu']['git']} at that commit), with
      claude-manager/scripts/macos/qemu-patches/*.patch applied, configured with only the
      devices in claude-manager/scripts/macos/qemu-devices.mak
  sources/{names['dtc']}
      libfdt, at the commit QEMU's subprojects/dtc.wrap pins
  sources/{names['keycodemapdb']}
      the key code tables QEMU generates code from (subprojects/keycodemapdb.wrap)
  sources/{names['glib']}
      glib {mac['glib']['version']}, linked statically
  sources/{names['gvdb']}
      glib's gvdb submodule
  sources/{pcre2[0]}
  sources/{pcre2[1]}
      pcre2 and Meson's build files for it, as glib's subprojects/pcre2.wrap pins them
  sources/{names['proxy-libintl']}
      the commit glib's subprojects/proxy-libintl.wrap pins
  sources/{names['libffi']}
      libffi. glib's libffi.wrap names the branch "{libffi['branch']}" of
      {libffi['git']}; on {libffi['checked']}
      that branch was at this commit, the one the Windows lock pins.

  The firmware in Contents/Resources/qemu/share (edk2-aarch64-code.fd, edk2-arm-vars.fd) is
  QEMU's own pc-bios/ files, unmodified; their source is roms/edk2 in sources/{release}.

Windows: linux\\qemu\\cm-sandbox.exe
  Built by claude-manager/scripts/windows/build-qemu.sh from the commits in
  claude-manager/{WINDOWS_LOCK}, with Homebrew's mingw-w64 {toolchain['mingw-w64']},
  GCC {toolchain['gcc']} and binutils {toolchain['binutils']}:

  QEMU, dtc, keycodemapdb, glib, gvdb, pcre2, proxy-libintl and libffi
      as above, with claude-manager/scripts/windows/qemu-patches/*.patch applied to QEMU
      instead (patch 0003 adds claude-manager/apps/desktop/src-tauri/icons/icon.ico as
      pc-bios/claude-manager.ico)
  sources/{names['pixman']}
      pixman {windows['pixman']['version']}
  sources/{names['zlib']}
      zlib {windows['zlib']['version']}

  The GCC and mingw-w64 runtimes are linked in under their own terms: the GCC Runtime Library
  Exception, and mingw-w64's public domain and permissive licenses.

Windows: the other files in linux\\qemu\\
  The data files and firmware images come from QEMU for Windows {lock['release']['version']} by Stefan Weil
  (pinned in claude-manager/{WINDOWS_STOCK}); its own program and DLLs are removed. They
  are built from the official QEMU source release:

  sources/{release}
      QEMU {lock['release']['version']} as qemu.org publishes it; roms/ holds the firmware sources

Rebuilding
  The two scripts are the exact build instructions. They fetch the same commits with git (each
  archive in sources/ is the tree of that commit), build the libraries statically, apply the
  patches, configure QEMU with the options written in them, and refuse a result that needs a
  library the system does not provide. From a copy of claude-manager/:

    scripts/macos/build-qemu.sh <output folder>     macOS on Apple silicon, Xcode tools
    scripts/windows/build-qemu.sh <output folder>   macOS, Homebrew mingw-w64 as above

  Without network access, unpack each archive where the script would fetch it and follow its
  steps by hand.
"""


def add_file(stream, name, data, executable=False):
    info = tarfile.TarInfo(f"{TOP}/{name}")
    info.size, info.mtime, info.mode = len(data), MTIME, 0o755 if executable else 0o644
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    stream.addfile(info, io.BytesIO(data))


def add_folder(stream, name):
    info = tarfile.TarInfo(f"{TOP}/{name}" if name else TOP)
    info.type, info.mtime, info.mode = tarfile.DIRTYPE, MTIME, 0o755
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    stream.addfile(info)


def assemble(root, found, output):
    files = {f"sources/{file}": (path.read_bytes(), False) for file, path, _ in found}
    for relative in repository_files(root):
        path = root / relative
        files[f"claude-manager/{relative}"] = (path.read_bytes(), bool(path.stat().st_mode & 0o111))
    sums = "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, (data, _) in sorted(files.items()))
    files["SHA256SUMS"] = (sums.encode(), False)
    files["README.txt"] = (readme(root, found).encode(), False)
    folders = {"/".join(name.split("/")[:depth]) for name in files for depth in range(1, name.count("/") + 1)}
    entries = sorted([(name, None) for name in folders | {""}] + list(files.items()))
    partial = output.with_name(output.name + ".part")
    with tarfile.open(partial, "w:xz", format=tarfile.GNU_FORMAT, preset=6) as stream:
        for name, value in entries:
            if value is None:
                add_folder(stream, name)
            else:
                add_file(stream, name, value[0], value[1])
    size = partial.stat().st_size
    if size > ASSET_LIMIT:
        partial.unlink()
        raise Failure(f"the source archive is {size} bytes; GitHub takes at most {ASSET_LIMIT} per file")
    os.replace(partial, output)


def build(root, cache, output):
    key = cache_key(root)
    archives = cache / "archives"
    cached = archives / f"qemu-source-{key[:16]}.tar.xz"
    record = cached.with_name(cached.name + ".sha256")
    if not (cached.is_file() and record.is_file() and record.read_text().strip() == sha256(cached)):
        found = sources(root, cache)
        archives.mkdir(parents=True, exist_ok=True)
        say("Writing the QEMU source archive")
        assemble(root, found, cached)
        record.write_text(sha256(cached) + "\n")
        for other in archives.iterdir():
            if other.name.startswith("qemu-source-") and other.name not in (cached.name, record.name):
                other.unlink()
    else:
        say(f"Reusing {cached}")
    output.parent.mkdir(parents=True, exist_ok=True)
    output.unlink(missing_ok=True)
    if subprocess.run(["cp", "-c", str(cached), str(output)], capture_output=True).returncode != 0:
        shutil.copyfile(cached, output)
    print(output, output.stat().st_size, sha256(output))


def verify(archive, root):
    """The archive's own SHA256SUMS hold, and it carries the pinned archives and release."""
    lock = load(root, LOCK)
    with tarfile.open(archive, "r:xz") as stream:
        members = stream.getmembers()
        digests, sums = {}, None
        for member in members:
            if member.name != TOP and not member.name.startswith(TOP + "/"):
                raise Failure(f"{archive} has {member.name} outside {TOP}/")
            if member.isfile():
                data = stream.extractfile(member).read()
                name = member.name[len(TOP) + 1:]
                if name == "SHA256SUMS":
                    sums = data.decode()
                else:
                    digests[name] = hashlib.sha256(data).hexdigest()
    if sums is None or "README.txt" not in digests:
        raise Failure(f"{archive} lacks its README.txt or SHA256SUMS")
    listed = dict(reversed(line.split("  ", 1)) for line in sums.splitlines())
    if set(listed) != set(digests) - {"README.txt"} or any(digests[name] != value for name, value in listed.items()):
        raise Failure(f"{archive}'s SHA256SUMS does not match its files")
    wanted = {f"sources/{entry['name']}-{entry['commit']}.tar.gz": entry["sha256"] for entry in lock["archives"]}
    wanted[f"sources/{lock['release']['url'].rsplit('/', 1)[1]}"] = lock["release"]["sha256"]
    for name, digest in wanted.items():
        if digests.get(name) != digest:
            raise Failure(f"{archive} lacks {name} with the pinned SHA-256")
    print(f"{archive}: {len(digests)} files, the pinned sources and the build files")


def main(arguments):
    parser = argparse.ArgumentParser(prog="qemu_source.py")
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--cache", type=Path, help="default: <root>/target/qemu-source")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("pin")
    commands.add_parser("fetch")
    make = commands.add_parser("build")
    make.add_argument("--output", type=Path, required=True)
    check = commands.add_parser("verify")
    check.add_argument("archive", type=Path)
    options = parser.parse_args(arguments)
    cache = options.cache or options.root / "target/qemu-source"
    try:
        if options.command == "pin":
            pin(options.root, cache)
        elif options.command == "fetch":
            say(f"{len(sources(options.root, cache))} QEMU sources are in {cache / 'downloads'}")
        elif options.command == "build":
            build(options.root, cache, options.output)
        else:
            verify(options.archive, options.root)
    except (Failure, KeyError, OSError, tarfile.TarError, configparser.Error) as error:
        print(f"qemu_source.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
