"""Offline tests of qemu_source.py: `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`."""

import contextlib
import hashlib
import io
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qemu_source  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
COMMIT = "a" * 40


def tar_gz(path, top, files):
    with tarfile.open(path, "w:gz") as stream:
        for name, text in files.items():
            data = text.encode()
            info = tarfile.TarInfo(f"{top}/{name}")
            info.size = len(data)
            stream.addfile(info, io.BytesIO(data))
    return path


class Folder(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)


class Addresses(unittest.TestCase):
    def test_forges_serve_a_commit_as_a_tarball(self):
        self.assertEqual(qemu_source.archive_url("https://github.com/qemu/qemu.git", COMMIT),
                         f"https://github.com/qemu/qemu/archive/{COMMIT}.tar.gz")
        port = "https://gitlab.freedesktop.org/gstreamer/meson-ports/libffi"
        self.assertEqual(qemu_source.archive_url(f"{port}.git", COMMIT),
                         f"{port}/-/archive/{COMMIT}/libffi-{COMMIT}.tar.gz")
        for git, commit in (("http://github.com/qemu/qemu", COMMIT), ("https://example.org/qemu", COMMIT),
                            ("https://github.com/qemu/qemu", "main")):
            with self.assertRaises(qemu_source.Failure):
                qemu_source.archive_url(git, commit)


class Wraps(Folder):
    def test_reads_the_commits_and_files_the_wraps_pin(self):
        glib = tar_gz(self.folder / "glib.tar.gz", "glib-x", {
            "subprojects/gvdb.wrap": f"[wrap-git]\nurl=https://gitlab.gnome.org/GNOME/gvdb.git\nrevision={COMMIT}\n",
            "subprojects/proxy-libintl.wrap":
                f"[wrap-git]\nurl = https://github.com/frida/proxy-libintl.git\nrevision = {COMMIT}\n",
            "subprojects/libffi.wrap": "[wrap-git]\nurl=https://example.org/libffi.git\nrevision=meson\n",
            "subprojects/pcre2.wrap":
                "[wrap-file]\nsource_url = https://example.org/p.tar.bz2\nsource_filename = p.tar.bz2\n"
                "source_hash = 11\npatch_url = https://example.org/patch\npatch_filename = p.zip\npatch_hash = 22\n",
        })
        self.assertEqual(qemu_source.glib_subprojects(glib), [
            ("proxy-libintl", "https://github.com/frida/proxy-libintl", COMMIT),
            ("gvdb", "https://github.com/GNOME/gvdb", COMMIT)])
        self.assertEqual(qemu_source.pcre2_files(glib), [("p.tar.bz2", "https://example.org/p.tar.bz2", "11"),
                                                          ("p.zip", "https://example.org/patch", "22")])
        with self.assertRaisesRegex(qemu_source.Failure, "does not pin a commit"):
            qemu_source.git_wrap(glib, "libffi")
        with self.assertRaisesRegex(qemu_source.Failure, "has no subprojects/dtc.wrap"):
            qemu_source.git_wrap(glib, "dtc")


class Downloads(Folder):
    def test_a_cached_file_with_the_pinned_digest_is_used_as_it_is(self):
        path = self.folder / "x.tar.gz"
        path.write_bytes(b"pinned")
        with mock.patch.object(subprocess, "run", side_effect=AssertionError("downloaded again")):
            qemu_source.download("https://example.org/x.tar.gz", path, hashlib.sha256(b"pinned").hexdigest())

    def test_other_bytes_are_refused_and_not_kept(self):
        path = self.folder / "x.tar.gz"
        path.write_bytes(b"changed")

        def fake_curl(arguments, **_):
            Path(arguments[arguments.index("-o") + 1]).write_bytes(b"served")
            return subprocess.CompletedProcess(arguments, 0)

        with mock.patch.object(subprocess, "run", side_effect=fake_curl), mock.patch.object(qemu_source, "say"):
            with self.assertRaisesRegex(qemu_source.Failure, "not the pinned"):
                qemu_source.download("https://example.org/x.tar.gz", path, hashlib.sha256(b"pinned").hexdigest())
        self.assertEqual(list(self.folder.iterdir()), [])

    def test_a_commit_without_a_pinned_archive_asks_for_pin(self):
        with self.assertRaisesRegex(qemu_source.Failure, "run qemu_source.py pin"):
            qemu_source.pinned({"archives": []}, "qemu", "https://github.com/qemu/qemu", COMMIT)


class Locks(unittest.TestCase):
    def test_every_commit_the_builds_fetch_has_a_pinned_archive(self):
        lock = qemu_source.load(ROOT, qemu_source.LOCK)
        for name, git, commit in qemu_source.locked_components(ROOT):
            entry = qemu_source.pinned(lock, name, git, commit)
            self.assertEqual(entry["url"], qemu_source.archive_url(git, commit))
            self.assertRegex(entry["sha256"], "^[0-9a-f]{64}$")
        stock = qemu_source.load(ROOT, qemu_source.WINDOWS_STOCK)
        self.assertEqual(lock["release"]["version"], stock["version"])
        self.assertEqual(lock["release"]["url"], f"https://download.qemu.org/qemu-{stock['version']}.tar.xz")


class Archive(Folder):
    """A small stand-in repository and sources: the archive is the same bytes every time."""

    def setUp(self):
        super().setUp()
        self.root = self.folder / "repository"
        for relative in qemu_source.REPOSITORY_FILES:
            (self.root / relative).parent.mkdir(parents=True, exist_ok=True)
            (self.root / relative).write_text(f"{relative}\n")
        locks = {
            qemu_source.MAC_LOCK: {"qemu": {"version": "11.1.0", "git": "q", "commit": COMMIT},
                                   "glib": {"version": "2.86.3", "git": "g", "commit": COMMIT}},
            qemu_source.WINDOWS_LOCK: {"qemu": {"version": "11.1.0", "git": "q", "commit": COMMIT},
                                       "glib": {"version": "2.86.3", "git": "g", "commit": COMMIT},
                                       "pixman": {"version": "0.46.4"}, "zlib": {"version": "1.3.2"},
                                       "toolchain": {"mingw-w64": "14", "gcc": "16", "binutils": "2.47"}},
            qemu_source.LOCK: {"archives": [], "release": {"version": "11.1.0", "url": "https://x/qemu-11.1.0.tar.xz",
                                                            "sha256": "0" * 64},
                               "libffi_branch": {"git": "l", "branch": "meson", "commit": COMMIT,
                                                 "checked": "2026-11-29"}},
        }
        for relative, document in locks.items():
            (self.root / relative).write_text(json.dumps(document))
        for folder in qemu_source.PATCH_FOLDERS:
            (self.root / folder).mkdir(parents=True, exist_ok=True)
            (self.root / folder / "0001-change.patch").write_text("--- a\n+++ b\n")
        (self.root / "scripts/macos/build-qemu.sh").chmod(0o755)
        self.found = []
        for what in ("qemu", "dtc", "keycodemapdb", "glib", "gvdb", "pcre2", "pcre2-patch", "proxy-libintl", "libffi",
                     "pixman", "zlib", "release"):
            path = self.folder / f"{what}.tar.gz"
            path.write_bytes(what.encode())
            self.found.append((path.name, path, what))

    def test_the_same_inputs_give_the_same_bytes(self):
        first, second = self.folder / "first.tar.xz", self.folder / "second.tar.xz"
        qemu_source.assemble(self.root, self.found, first)
        qemu_source.assemble(self.root, list(reversed(self.found)), second)
        self.assertEqual(first.read_bytes(), second.read_bytes())
        with tarfile.open(first, "r:xz") as stream:
            members = stream.getmembers()
        names = [member.name for member in members]
        self.assertEqual(names, sorted(names))
        self.assertEqual({(member.uid, member.gid, member.uname, member.gname, member.mtime) for member in members},
                         {(0, 0, "", "", qemu_source.MTIME)})
        modes = {member.name: member.mode for member in members}
        self.assertEqual(modes["qemu-source/claude-manager/scripts/macos/build-qemu.sh"], 0o755)
        self.assertEqual(modes["qemu-source/sources/qemu.tar.gz"], 0o644)
        self.assertIn("qemu-source/README.txt", names)
        self.assertIn("qemu-source/claude-manager/scripts/windows/qemu-patches/0001-change.patch", names)

    def test_verify_checks_the_listed_digests(self):
        archive = self.folder / "archive.tar.xz"
        qemu_source.assemble(self.root, self.found, archive)
        lock = self.root / qemu_source.LOCK
        document = json.loads(lock.read_text())
        document["release"].update(url="https://x/release.tar.gz", sha256=hashlib.sha256(b"release").hexdigest())
        lock.write_text(json.dumps(document))
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            qemu_source.verify(archive, self.root)
        self.assertIn("the pinned sources and the build files", printed.getvalue())
        document["release"]["sha256"] = "1" * 64
        lock.write_text(json.dumps(document))
        with self.assertRaisesRegex(qemu_source.Failure, "pinned SHA-256"):
            qemu_source.verify(archive, self.root)

    def test_the_cache_key_follows_every_build_file(self):
        before = qemu_source.cache_key(self.root)
        (self.root / qemu_source.PATCH_FOLDERS[1] / "0001-change.patch").write_text("--- a\n+++ c\n")
        self.assertNotEqual(qemu_source.cache_key(self.root), before)


if __name__ == "__main__":
    unittest.main()
