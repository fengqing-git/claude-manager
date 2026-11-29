"""Offline tests: `python3 -I -m unittest discover -s scripts/linux-packages -p 'test_*.py'`."""

import hashlib
import io
import json
import lzma
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import debian  # noqa: E402
import packages  # noqa: E402
import resolve  # noqa: E402


def fake_deb(package, version, architecture, copyright_text=b"Copyright: test\n", depends=""):
    def tar(entries):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w") as archive:
            for name, content in entries:
                info = tarfile.TarInfo(name)
                info.size = len(content)
                archive.addfile(info, io.BytesIO(content))
        return lzma.compress(data.getvalue())

    control = "Package: {}\nVersion: {}\nArchitecture: {}\n".format(package, version, architecture)
    if depends:
        control += "Depends: {}\n".format(depends)
    members = [
        ("debian-binary", b"2.0\n"),
        ("control.tar.xz", tar([("./control", control.encode())])),
        ("data.tar.xz", tar([("./usr/share/doc/{}/copyright".format(package), copyright_text)] if copyright_text else [])),
    ]
    output = b"!<arch>\n"
    for name, data in members:
        header = "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n".format(name, 0, 0, 0, 644, len(data))
        output += header.encode() + data + (b"\n" if len(data) % 2 else b"")
    return output


class Versions(unittest.TestCase):
    def test_dpkg_ordering(self):
        for left, right in [("1.0", "1.0~rc1"), ("1:0.1", "9.9"), ("2.47.3-0+deb13u1", "2.47.3-0"),
                            ("5.40.1-6+deb13u1", "5.40.1-6"), ("1.0a", "1.0"), ("10", "9")]:
            self.assertGreater(debian.compare_versions(left, right), 0, (left, right))
            self.assertLess(debian.compare_versions(right, left), 0, (left, right))
        self.assertEqual(debian.compare_versions("1:2.0-1", "1:2.0-1"), 0)

    def test_relations(self):
        groups = debian.relations("libc6 (>= 2.38), perl:any, git-man (<< 1:2.47.3-.) | foo [amd64]")
        self.assertEqual(groups[0], [("libc6", ">=", "2.38")])
        self.assertEqual(groups[1], [("perl", None, None)])
        self.assertEqual(groups[2], [("git-man", "<<", "1:2.47.3-."), ("foo", None, None)])

    def test_pool_names_drop_the_epoch(self):
        self.assertEqual(debian.pool_file_name("git", "1:2.47.3-0+deb13u1", "arm64"), "git_2.47.3-0+deb13u1_arm64.deb")


def stanza(package, version, depends="", provides=""):
    return {"Package": package, "Version": version, "Architecture": "arm64", "Depends": depends,
            "Provides": provides, "Filename": "pool/main/x/{0}/{0}_{1}_arm64.deb".format(package, version),
            "Size": "10", "SHA256": "0" * 64, "_archive": "debian", "_suite": "trixie"}


class Closure(unittest.TestCase):
    def archive(self, *stanzas):
        archive = resolve.Archive("arm64")
        for fields in stanzas:
            archive.versions.setdefault(fields["Package"], []).append(fields)
        return archive

    def test_takes_only_what_the_image_lacks(self):
        archive = self.archive(
            stanza("git", "1:2.47.3-0+deb13u1", "libc6 (>= 2.38), perl, git-man (>> 1:2.47.3)"),
            stanza("git-man", "1:2.47.3-0+deb13u1"),
            stanza("perl", "5.40.1-6+deb13u1", "perl-base (= 5.40.1-6+deb13u1)"),
            stanza("libc6", "2.41-12"), stanza("perl-base", "5.40.1-6+deb13u1"),
        )
        chosen, upgrades = resolve.closure(archive, {"libc6": "2.41-12", "perl-base": "5.40.1-6+deb13u1"}, ["git"])
        self.assertEqual([fields["Package"] for fields in chosen], ["git", "git-man", "perl"])
        self.assertEqual(upgrades, [])

    def test_an_exact_dependency_on_a_newer_package_upgrades_it(self):
        archive = self.archive(
            stanza("perl", "5.40.1-7", "perl-base (= 5.40.1-7)"),
            stanza("perl-base", "5.40.1-7"),
        )
        chosen, upgrades = resolve.closure(archive, {"perl-base": "5.40.1-6"}, ["perl"])
        self.assertEqual(upgrades, ["perl-base"])
        self.assertEqual(len(chosen), 2)

    def test_virtual_packages_from_the_image_count(self):
        archive = self.archive(stanza("tool", "1", "awk"), stanza("mawk", "1", provides="awk"))
        chosen, _ = resolve.closure(archive, {"mawk": "1"}, ["tool"])
        self.assertEqual([fields["Package"] for fields in chosen], ["tool"])

    def test_unknown_packages_fail(self):
        with self.assertRaises(ValueError):
            resolve.closure(self.archive(stanza("tool", "1", "missing")), {}, ["tool"])


class Locks(unittest.TestCase):
    def test_the_repository_locks_are_well_formed(self):
        for arch in packages.ARCHES:
            lock = packages.load_lock(arch)
            self.assertEqual(lock["requested"], list(packages.REQUESTED))
            self.assertTrue(all(item["signing_keys"] for item in lock["indexes"]))

    def test_fetch_verify_and_stage_use_only_pinned_bytes(self):
        with tempfile.TemporaryDirectory() as work:
            work = Path(work)
            debs = {"git": fake_deb("git", "1:2.47.3-0+deb13u1", "arm64"),
                    "liberror-perl": fake_deb("liberror-perl", "0.17030-1", "all", copyright_text=None,
                                              depends="perl")}
            lock = {"version": 1, "release": "trixie", "arch": "arm64", "requested": ["git"], "indexes": [],
                    "packages": []}
            for name, data in debs.items():
                fields, _, _ = debian.control_and_copyright(data)
                file_name = debian.pool_file_name(name, fields["Version"], fields["Architecture"])
                lock["packages"].append({"package": name, "version": fields["Version"],
                                         "architecture": fields["Architecture"], "file": file_name,
                                         "url": "https://deb.debian.org/debian/pool/main/x/" + file_name,
                                         "suite": "trixie", "size": len(data),
                                         "sha256": hashlib.sha256(data).hexdigest()})
            (work / "arm64.json").write_text(json.dumps(lock))
            served = {package["url"]: debs[package["package"]] for package in lock["packages"]}

            def download(url, destination, size):
                destination.write_bytes(served[url])

            with mock.patch.object(packages, "HERE", work), mock.patch.object(packages, "download", download):
                # A package with neither its own copyright file nor a documentation link is refused.
                with self.assertRaises(ValueError):
                    packages.fetch("arm64", work / "cache")
                debs["liberror-perl"] = fake_deb("liberror-perl", "0.17030-1", "all")
                served = {package["url"]: debs[package["package"]] for package in lock["packages"]}
                for package in lock["packages"]:
                    package["size"] = len(debs[package["package"]])
                    package["sha256"] = hashlib.sha256(debs[package["package"]]).hexdigest()
                (work / "arm64.json").write_text(json.dumps(lock))
                packages.stage("arm64", work / "cache", work / "out")
                self.assertEqual(sorted(path.name for path in (work / "out").iterdir()),
                                 ["copyright", "git_2.47.3-0+deb13u1_arm64.deb", "liberror-perl_0.17030-1_all.deb"])
                packages.verify("arm64", work / "out")
                (work / "out" / "extra.deb").write_bytes(b"x")
                with self.assertRaises(ValueError):
                    packages.verify("arm64", work / "out")
                # A changed byte in the cache is downloaded again, never staged.
                cached = work / "cache" / lock["packages"][0]["file"]
                cached.write_bytes(cached.read_bytes()[:-1] + b"\0")
                packages.stage("arm64", work / "cache", work / "out")
                packages.verify("arm64", work / "out")


if __name__ == "__main__":
    unittest.main()
