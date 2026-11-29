"""The license files of QEMU and of everything linked into the QEMU programs the releases ship,
for THIRD-PARTY-LICENSES.txt (licenses.py). The texts come verbatim from the pinned sources that
qemu_source.py downloads and verifies, read from its cache without network access; the Windows
toolchain's runtimes, which have no pinned source there, from license-texts/qemu/. A missing or
changed source fails.
"""

import posixpath
import re
import tarfile
from pathlib import Path

import qemu_source

TOOLCHAIN_TEXTS = Path(__file__).resolve().parent / "license-texts/qemu"
BOTH = "cm-sandbox on macOS and Windows"
WINDOWS = "cm-sandbox on Windows"

# What `qemu_source.sources` calls each component: its name here, license, the files in its source
# that carry the license, and which programs it is in.
COMPONENTS = {
    "qemu": ("QEMU", "GPL-2.0-only", ("LICENSE", "COPYING", "COPYING.LIB"), BOTH),
    "dtc": ("libfdt (dtc)", "GPL-2.0-or-later OR BSD-2-Clause", ("README.license", "BSD-2-Clause", "GPL"), BOTH),
    "keycodemapdb": ("keycodemapdb", "GPL-2.0-or-later OR BSD-3-Clause", ("LICENSE.BSD", "LICENSE.GPL2"),
                     f"{BOTH}, as the key code tables generated from it"),
    "glib": ("glib", "LGPL-2.1-or-later", ("COPYING",), BOTH),
    "gvdb": ("gvdb", "LGPL-2.1-or-later", ("COPYING",), f"{BOTH}, as part of glib"),
    "pcre2": ("pcre2", "BSD-3-Clause WITH PCRE2-exception", ("LICENCE",), f"{BOTH}, as part of glib"),
    "proxy-libintl": ("proxy-libintl", "LGPL-2.0-or-later", ("COPYING",),
                      "cm-sandbox on Windows, and on macOS where the system has no libintl, as part of glib"),
    "libffi": ("libffi", "MIT", ("LICENSE",), f"{BOTH}, as part of glib"),
    "pixman": ("pixman", "MIT", ("COPYING",), WINDOWS),
    "zlib": ("zlib", "Zlib", ("LICENSE",), WINDOWS),
}
NOT_LINKED = {"pcre2-patch", "release"}
# Licenses this section may name besides those licenses.py accepts for crates and npm packages.
ACCEPTED = {"GPL-2.0-only", "GPL-2.0-or-later", "GPL-3.0-or-later", "LGPL-2.0-or-later", "LGPL-2.1-or-later",
            "ZPL-2.1"}


class Failure(Exception):
    pass


def member_texts(archive, names):
    """The files `names` at the top of the source archive `archive`, below its one top folder.
    A name may be a link to another file in the archive (glib's COPYING is one)."""
    wanted, files, links = set(names), {}, {}
    for _ in range(4):
        known = len(files) + len(links)
        with tarfile.open(archive, "r:*") as stream:
            for member in stream:
                relative = member.name.split("/", 1)[1] if "/" in member.name else ""
                if relative not in wanted or relative in files:
                    continue
                if member.isfile() and member.size <= 1 << 20:
                    files[relative] = stream.extractfile(member).read()
                elif member.issym():
                    links[relative] = posixpath.normpath(posixpath.join(posixpath.dirname(relative), member.linkname))
        wanted = {target for target in links.values() if target not in files and target not in links}
        if not wanted or len(files) + len(links) == known:
            break
    result = []
    for name in names:
        target = name
        while target in links and target not in files:
            target = links[target]
        if target not in files:
            raise Failure(f"{archive.name} has no {name}")
        result.append((name, files[target]))
    return result


def version(root, what, file):
    locks = {**qemu_source.load(root, qemu_source.MAC_LOCK), **qemu_source.load(root, qemu_source.WINDOWS_LOCK)}
    commit = re.search(r"-([0-9a-f]{40})\.tar\.gz$", file)
    pinned = (locks.get(what) or {}).get("version")
    if what == "pcre2":
        return re.fullmatch(r"pcre2-([0-9.]+)\.tar\.bz2", file).group(1)
    if pinned and commit:
        return f"{pinned} (commit {commit.group(1)[:12]})"
    return f"commit {commit.group(1)[:12]}" if commit else "?"


def components(root, cache):
    """[(name, version, license, origin, used in, [(file, bytes)])] for QEMU, each library and
    subproject linked into it, and the Windows build's toolchain runtimes."""
    try:
        found = qemu_source.sources(root, cache, offline=True)
    except qemu_source.Failure as error:
        raise Failure(str(error))
    whats = {what for _, _, what in found} - NOT_LINKED
    if whats != set(COMPONENTS):
        raise Failure(f"qemu_licenses.py knows {sorted(COMPONENTS)}, but the QEMU sources are {sorted(whats)}")
    lock = qemu_source.load(root, qemu_source.LOCK)
    urls = {f"{entry['name']}-{entry['commit']}.tar.gz": entry["url"] for entry in lock["archives"]}
    for _, path, what in found:
        if what == "glib":
            urls.update({file: url for file, url, _ in qemu_source.pcre2_files(path)})
    result = []
    for file, path, what in found:
        if what in NOT_LINKED:
            continue
        name, expression, names, used = COMPONENTS[what]
        origin = f"{urls[file]} ({file} in the QEMU source archive)"
        result.append((name, version(root, what, file), expression, origin, used, member_texts(path, names)))
    toolchain = qemu_source.load(root, qemu_source.WINDOWS_LOCK)["toolchain"]
    result.append(("mingw-w64 runtime", toolchain["mingw-w64"], "ZPL-2.1",
                   "https://www.mingw-w64.org/ (Homebrew's mingw-w64, as qemu-build-lock.json pins it)", WINDOWS,
                   [("COPYING", toolchain_text("mingw-w64-runtime.txt"))]))
    result.append(("GCC runtime library (libgcc)", toolchain["gcc"], "GPL-3.0-or-later WITH GCC-exception-3.1",
                   "https://gcc.gnu.org/ (Homebrew's mingw-w64 GCC, as qemu-build-lock.json pins it)", WINDOWS,
                   [("GCC Runtime Library Exception 3.1", toolchain_text("GCC-exception-3.1.txt")),
                    ("GNU General Public License 3", toolchain_text("GPL-3.0-or-later.txt"))]))
    return result


def toolchain_text(name):
    path = TOOLCHAIN_TEXTS / name
    if not path.is_file():
        raise Failure(f"license-texts/qemu/ has no {name}")
    return path.read_bytes()
