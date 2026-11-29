"""Offline tests of qemu_licenses.py and qemu_source.py's offline reads:
`python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`."""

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
import licenses  # noqa: E402
import qemu_licenses  # noqa: E402
import qemu_source  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
COMMIT = "b" * 40


def archive(path, top, files, links=None):
    with tarfile.open(path, "w:gz") as stream:
        for name, text in files.items():
            data = text.encode()
            info = tarfile.TarInfo(f"{top}/{name}")
            info.size = len(data)
            stream.addfile(info, io.BytesIO(data))
        for name, target in (links or {}).items():
            info = tarfile.TarInfo(f"{top}/{name}")
            info.type, info.linkname = tarfile.SYMTYPE, target
            stream.addfile(info)
    return path


class Folder(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)


class Members(Folder):
    def test_reads_the_named_files_following_links_inside_the_archive(self):
        path = archive(self.folder / "glib.tar.gz", "glib-x", {
            "LICENSES/LGPL-2.1-or-later.txt": "LGPL text", "README": "readme", "sub/COPYING": "not this one"},
            links={"COPYING": "LICENSES/LGPL-2.1-or-later.txt"})
        self.assertEqual(qemu_licenses.member_texts(path, ("COPYING", "README")),
                         [("COPYING", b"LGPL text"), ("README", b"readme")])
        with self.assertRaisesRegex(qemu_licenses.Failure, "has no LICENSE"):
            qemu_licenses.member_texts(path, ("LICENSE",))

    def test_a_link_out_of_the_archive_is_not_followed(self):
        path = archive(self.folder / "x.tar.gz", "x", {}, links={"COPYING": "../../etc/passwd"})
        with self.assertRaisesRegex(qemu_licenses.Failure, "has no COPYING"):
            qemu_licenses.member_texts(path, ("COPYING",))


class Offline(Folder):
    def test_a_missing_or_changed_source_fails_without_downloading(self):
        path = self.folder / "qemu.tar.gz"
        with mock.patch.object(subprocess, "run", side_effect=AssertionError("downloaded")):
            with self.assertRaisesRegex(qemu_source.Failure, "is missing; run qemu_source.py fetch"):
                qemu_source.download("https://example.org/q.tar.gz", path, "0" * 64, offline=True)
            path.write_bytes(b"changed")
            with self.assertRaisesRegex(qemu_source.Failure, "is not the pinned"):
                qemu_source.download("https://example.org/q.tar.gz", path, "0" * 64, offline=True)
        self.assertTrue(path.exists())


class Components(Folder):
    """A stand-in cache: every component's source with its license files."""

    def setUp(self):
        super().setUp()
        self.root = self.folder / "repository"
        locks = {
            qemu_source.MAC_LOCK: {"qemu": {"version": "11.1.0"}, "glib": {"version": "2.86.3"}},
            qemu_source.WINDOWS_LOCK: {"qemu": {"version": "11.1.0"}, "glib": {"version": "2.86.3"},
                                       "pixman": {"version": "0.46.4"}, "zlib": {"version": "1.3.2"},
                                       "toolchain": {"mingw-w64": "14.0.0", "gcc": "16.2.0", "binutils": "2.47"}},
            qemu_source.LOCK: {"archives": [{"name": what, "commit": COMMIT, "url": f"https://example.org/{what}"}
                                            for what in qemu_licenses.COMPONENTS if what != "pcre2"]},
        }
        for relative, document in locks.items():
            (self.root / relative).parent.mkdir(parents=True, exist_ok=True)
            (self.root / relative).write_text(json.dumps(document))
        self.found = []
        for what, (_, _, names, _) in qemu_licenses.COMPONENTS.items():
            file = "pcre2-10.44.tar.bz2" if what == "pcre2" else f"{what}-{COMMIT}.tar.gz"
            files = {name: f"{what} {name}" for name in names}
            if what == "glib":
                files["subprojects/pcre2.wrap"] = (
                    "[wrap-file]\nsource_url = https://example.org/pcre2-10.44.tar.bz2\n"
                    "source_filename = pcre2-10.44.tar.bz2\nsource_hash = 11\n"
                    "patch_url = https://example.org/patch\npatch_filename = p.zip\npatch_hash = 22\n")
            self.found.append((file, archive(self.folder / file, f"{what}-top", files), what))
        self.found.append(("qemu-11.1.0.tar.xz", self.folder / "release", "release"))

    def components(self):
        with mock.patch.object(qemu_source, "sources", return_value=sorted(self.found)):
            return qemu_licenses.components(self.root, self.folder / "cache")

    def test_every_component_and_the_windows_runtimes_with_their_texts(self):
        found = {name: (version, expression, used, files) for name, version, expression, _, used, files
                 in self.components()}
        self.assertEqual(len(found), len(qemu_licenses.COMPONENTS) + 2)
        self.assertEqual(found["QEMU"][0], f"11.1.0 (commit {COMMIT[:12]})")
        self.assertEqual([name for name, _ in found["QEMU"][3]], ["LICENSE", "COPYING", "COPYING.LIB"])
        self.assertEqual(found["QEMU"][3][1][1], b"qemu COPYING")
        self.assertEqual(found["pcre2"][0], "10.44")
        self.assertEqual(found["gvdb"][0], f"commit {COMMIT[:12]}")
        self.assertIn("Windows", found["mingw-w64 runtime"][2])
        self.assertEqual(found["GCC runtime library (libgcc)"][1], "GPL-3.0-or-later WITH GCC-exception-3.1")

    def test_a_license_file_missing_from_a_source_fails(self):
        file, _, what = next(item for item in self.found if item[2] == "dtc")
        self.found.remove((file, self.folder / file, what))
        self.found.append((file, archive(self.folder / file, "dtc-top", {"README.license": "x"}), what))
        with self.assertRaisesRegex(qemu_licenses.Failure, "has no BSD-2-Clause"):
            self.components()

    def test_a_component_it_does_not_know_fails(self):
        self.found.append(("slirp-x.tar.gz", self.folder / "slirp", "slirp"))
        with self.assertRaisesRegex(qemu_licenses.Failure, "slirp"):
            self.components()

    def test_the_section_says_what_each_is_in(self):
        problems = []
        with mock.patch.object(qemu_source, "sources", return_value=sorted(self.found)):
            packages = licenses.qemu_packages(self.root, self.folder / "cache", problems)
        self.assertEqual(problems, [])
        (self.folder / "LICENSE").write_text("Apache")
        (self.folder / "NOTICE").write_text("Claude Manager")
        text = licenses.render(self.folder, [("QEMU and what is linked into it", packages)])
        self.assertIn("QEMU and what is linked into it (12)", text)
        self.assertIn("\nzlib 1.3.2 (commit bbbbbbbbbbbb)\nLicense: Zlib\n", text)
        self.assertIn("In: cm-sandbox on Windows\n", text)


class Sync(unittest.TestCase):
    def test_the_components_are_what_the_builds_fetch(self):
        fetched = {name for name, _, _ in qemu_source.locked_components(ROOT)}
        fetched |= {"dtc", "keycodemapdb", "gvdb", "proxy-libintl", "pcre2"}
        self.assertEqual(set(qemu_licenses.COMPONENTS), fetched)

    def test_the_mingw_text_is_the_one_the_locked_toolchain_carries(self):
        version = qemu_source.load(ROOT, qemu_source.WINDOWS_LOCK)["toolchain"]["mingw-w64"]
        kegs = sorted(Path("/opt/homebrew/Cellar/mingw-w64").glob(f"{version}*/COPYING"))
        if not kegs:
            self.skipTest(f"Homebrew's mingw-w64 {version} is not installed")
        vendored = (qemu_licenses.TOOLCHAIN_TEXTS / "mingw-w64-runtime.txt").read_bytes()
        self.assertEqual(hashlib.sha256(vendored).digest(), hashlib.sha256(kegs[-1].read_bytes()).digest())


if __name__ == "__main__":
    unittest.main()
