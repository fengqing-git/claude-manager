"""Offline tests: `python3 -I -m unittest discover -s scripts/release -p 'test_*.py'`."""

import base64
import contextlib
import hashlib
import io
import json
import lzma
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helper  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
OPENSSL = os.environ.get("CM_RELEASE_OPENSSL", "/opt/homebrew/opt/openssl@3/bin/openssl")
SHA = "ab" * 32
COMMIT = "c" * 40


def quiet(function, *arguments):
    """Runs a helper command and returns what it printed."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output):
        function(*arguments)
    return output.getvalue()


def has_openssl3():
    try:
        return subprocess.run([OPENSSL, "version"], capture_output=True, text=True).stdout.startswith("OpenSSL 3")
    except OSError:
        return False


class Folder(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)

    def json_file(self, name, document):
        path = self.folder / name
        path.write_text(json.dumps(document, ensure_ascii=False), encoding="utf-8")
        return str(path)

    def release_document(self, platform="macos-arm64", text="0.1.50"):
        return {"typ": "release", "v": 1, "version": text, "platform": platform,
                "file": helper.artifact_name(text, platform), "size": 1234, "sha256": SHA,
                "createdAt": "2026-11-28T01:02:03Z"}


class Notes(Folder):
    def test_keeps_the_languages_in_a_fixed_order(self):
        notes = helper.checked_notes({"en": "Fixes.", "zh-TW": "修正。\n\t第二行"})
        self.assertEqual(list(notes), ["zh-TW", "en"])

    def test_refuses_what_the_app_cannot_show(self):
        for bad in ({}, {"fr": "x"}, {"en": ""}, {"en": "  "}, {"en": 3}, {"en": "x" * 8001},
                    {"en": "bell\x07"}, {"en": "a\rb"}, {"en": "c1\x85"}, ["en"]):
            with self.assertRaises(helper.Failure, msg=repr(bad)):
                helper.checked_notes(bad)
        helper.checked_notes({"en": "x" * 8000})

    def test_github_text_has_one_section_per_language(self):
        notes = self.json_file("notes.json", {"en": "Faster.\n", "zh-CN": "更快。", "zh-TW": "更快。"})
        out = self.folder / "body.md"
        helper.body(notes, "0.1.50", str(out))
        self.assertEqual(out.read_text(encoding="utf-8"),
                         "## 繁體中文\n\n更快。\n\n## 简体中文\n\n更快。\n\n## English\n\nFaster.\n")
        helper.body("-", "0.1.50", str(out))
        self.assertEqual(out.read_text(encoding="utf-8"), "Claude Manager 0.1.50\n")


class Pointers(Folder):
    def test_a_pointer_is_the_release_document_typed_latest_with_the_notes(self):
        release = self.json_file("release.json", self.release_document())
        notes = self.json_file("notes.json", {"zh-TW": "新功能", "en": "New"})
        out = self.folder / "latest.json"
        helper.pointer(release, notes, str(out))
        data = out.read_bytes()
        expected = ('{"v":1,"typ":"latest","version":"0.1.50","platform":"macos-arm64",'
                    '"file":"Claude-Manager-0.1.50-macos-arm64.zip","size":1234,"sha256":"' + SHA + '",'
                    '"createdAt":"2026-11-28T01:02:03Z","notes":{"zh-TW":"新功能","en":"New"}}')
        self.assertEqual(data, expected.encode("utf-8"))
        printed = quiet(helper.pointer_facts, str(out), "macos-arm64", notes)
        self.assertEqual(printed.split(), ["0.1.50", "Claude-Manager-0.1.50-macos-arm64.zip", "1234", SHA])

    def test_without_notes_the_field_is_left_out(self):
        release = self.json_file("release.json", self.release_document("windows-x64"))
        out = self.folder / "latest.json"
        helper.pointer(release, "-", str(out))
        self.assertNotIn("notes", json.loads(out.read_bytes()))
        quiet(helper.pointer_facts, str(out), "windows-x64", "-")
        notes = self.json_file("notes.json", {"en": "New"})
        with self.assertRaises(helper.Failure):
            quiet(helper.pointer_facts, str(out), "windows-x64", notes)

    def test_the_app_refuses_pointers_that_are_not_exactly_right(self):
        good = dict(self.release_document(), typ="latest")
        quiet(helper.pointer_facts, self.json_file("good.json", good), "macos-arm64")
        changes = [{"typ": "release"}, {"v": True}, {"v": 2}, {"platform": "windows-x64"},
                   {"file": "other.zip"}, {"size": True}, {"size": 0}, {"size": 3 << 30},
                   {"sha256": SHA.upper()}, {"createdAt": "2026-11-28"}, {"version": "1.2"},
                   {"notes": {"de": "x"}}, {"extra": 1}]
        for change in changes:
            with self.assertRaises(helper.Failure, msg=repr(change)):
                quiet(helper.pointer_facts, self.json_file("bad.json", dict(good, **change)), "macos-arm64")

    def test_release_documents_round_trip(self):
        artifact = self.folder / helper.artifact_name("0.1.50", "windows-x64")
        artifact.write_bytes(b"MZ" + b"\0" * 100)
        out = self.folder / "payload.json"
        helper.payload("0.1.50", "windows-x64", str(artifact), "2026-11-28T01:02:03Z", str(out))
        self.assertEqual(out.read_bytes()[:30], b'{"typ":"release","v":1,"versio')
        printed = quiet(helper.check_payload, str(out), "0.1.50", "windows-x64", str(artifact))
        self.assertEqual(printed.split(), ["102", hashlib.sha256(artifact.read_bytes()).hexdigest()])
        with self.assertRaises(helper.Failure):
            helper.payload("0.1.50", "windows-x64", str(artifact), "yesterday", str(out))

    def test_versions_only_move_forward(self):
        helper.older("0.1.49", "0.1.50")
        helper.older("0.9.9", "0.10.0")
        for earlier, later in (("0.1.50", "0.1.50"), ("0.2.0", "0.1.50"), ("0.1", "0.1.50")):
            with self.assertRaises(helper.Failure):
                helper.older(earlier, later)


class Patches(Folder):
    PREFIX = ('{"v":1,"typ":"latest","version":"0.1.50","platform":"macos-arm64",'
              '"file":"Claude-Manager-0.1.50-macos-arm64.zip","size":1234,"sha256":"' + SHA + '",'
              '"createdAt":"2026-11-28T01:02:03Z"')

    def patch(self, source, platform="macos-arm64", text="0.1.50", size=100, digest="cd" * 32):
        return {"from": source, "file": helper.patch_file(text, platform, source), "size": size, "sha256": digest}

    def good(self):
        return dict(self.release_document(), typ="latest",
                    patches=[self.patch("0.1.49"), self.patch("0.1.47", size=1234), self.patch("0.1.9")])

    def test_patch_names(self):
        self.assertEqual(quiet(helper.patch_name, "0.1.55", "macos-arm64", "0.1.54"),
                         "Claude-Manager-0.1.55-macos-arm64-from-0.1.54.cmpatch\n")
        self.assertEqual(quiet(helper.patch_name, "0.2.0", "windows-x64", "0.1.10"),
                         "Claude-Manager-0.2.0-windows-x64-from-0.1.10-patch.exe\n")
        for arguments in (("0.1.55", "macos-arm64", "0.1.55"), ("0.1.55", "macos-arm64", "0.1.56"),
                          ("0.1.55", "linux", "0.1.54"), ("0.1.55", "macos-arm64", "0.1")):
            with self.assertRaises(helper.Failure, msg=repr(arguments)):
                quiet(helper.patch_name, *arguments)

    def test_the_app_and_the_release_scripts_agree_on_patches(self):
        source = (ROOT / "crates/cm-daemon/src/update/release.rs").read_text(encoding="utf-8")
        self.assertIn(f"const MAX_PATCHES: usize = {helper.MAX_PATCHES};", source)
        self.assertIn('"Claude-Manager-{version}-macos-arm64-from-{from}.cmpatch"', source)
        self.assertIn('"Claude-Manager-{version}-windows-x64-from-{from}-patch.exe"', source)
        script = (ROOT / "scripts/release/patches.sh").read_text(encoding="utf-8")
        self.assertIn(f"\npatch_source_count={helper.PATCH_SOURCES}\n", script)
        self.assertLessEqual(helper.PATCH_SOURCES, helper.MAX_PATCHES)

    def test_a_pointer_without_patches_is_the_same_bytes_as_before(self):
        release = self.json_file("release.json", self.release_document())
        for arguments in (("-",), ("-", "-")):
            out = self.folder / "latest.json"
            helper.pointer(release, *arguments, str(out))
            self.assertEqual(out.read_bytes(), (self.PREFIX + "}").encode())
            self.assertEqual(quiet(helper.pointer_patches, str(out), "macos-arm64"), "")

    def test_a_pointer_lists_the_patches_after_the_notes(self):
        release = self.json_file("release.json", self.release_document())
        notes = self.json_file("notes.json", {"en": "New"})
        lines = self.folder / "patches.txt"
        lines.write_text(f"0.1.49 {helper.patch_file('0.1.50', 'macos-arm64', '0.1.49')} 100 {'cd' * 32}\n"
                         f"0.1.9 {helper.patch_file('0.1.50', 'macos-arm64', '0.1.9')} 7 {'ef' * 32}\n")
        listed = self.folder / "patches.json"
        helper.patch_list("0.1.50", "macos-arm64", str(lines), str(listed))
        out = self.folder / "latest.json"
        helper.pointer(release, notes, str(listed), str(out))
        expected = (self.PREFIX + ',"notes":{"en":"New"},"patches":['
                    '{"from":"0.1.49","file":"Claude-Manager-0.1.50-macos-arm64-from-0.1.49.cmpatch","size":100,'
                    '"sha256":"' + "cd" * 32 + '"},'
                    '{"from":"0.1.9","file":"Claude-Manager-0.1.50-macos-arm64-from-0.1.9.cmpatch","size":7,'
                    '"sha256":"' + "ef" * 32 + '"}]}')
        self.assertEqual(out.read_bytes(), expected.encode())
        self.assertEqual(quiet(helper.pointer_facts, str(out), "macos-arm64", notes).split(),
                         ["0.1.50", "Claude-Manager-0.1.50-macos-arm64.zip", "1234", SHA])
        self.assertEqual(quiet(helper.pointer_patches, str(out), "macos-arm64"), lines.read_text())
        with self.assertRaises(helper.Failure):
            helper.pointer(release, notes, str(listed), "extra", str(out))

    def test_the_app_refuses_patches_that_are_not_exactly_right(self):
        good = self.good()
        quiet(helper.pointer_facts, self.json_file("good.json", good), "macos-arm64")
        entry = good["patches"][0]
        lists = [[], {}, "x", [self.patch(f"0.1.{n}") for n in range(40, 46)],
                 [dict(entry, extra=1)], [{k: v for k, v in entry.items() if k != "sha256"}], ["x"],
                 [self.patch("0.1.50")], [self.patch("0.1.51")], [self.patch("0.1.49"), self.patch("0.1.49")],
                 [self.patch("0.1")], [self.patch("v0.1.49")], [dict(entry, **{"from": 49})],
                 [dict(entry, file="Claude-Manager-0.1.50-macos-arm64-from-0.1.48.cmpatch")],
                 [self.patch("0.1.49", platform="windows-x64")], [self.patch("0.1.49", text="0.1.51")],
                 [self.patch("0.1.49", digest=SHA.upper())], [self.patch("0.1.49", digest="ab" * 31)],
                 [self.patch("0.1.49", size=0)], [self.patch("0.1.49", size=True)],
                 [self.patch("0.1.49", size=1235)], [self.patch("0.1.49", size="100")]]
        for patches in lists:
            with self.assertRaises(helper.Failure, msg=repr(patches)):
                quiet(helper.pointer_facts, self.json_file("bad.json", dict(good, patches=patches)), "macos-arm64")
            with self.assertRaises(helper.Failure, msg=repr(patches)):
                quiet(helper.pointer_patches, self.json_file("bad.json", dict(good, patches=patches)), "macos-arm64")
        with self.assertRaises(helper.Failure):
            quiet(helper.pointer_facts, self.json_file("bad.json", dict(good, extra=1)), "macos-arm64")
        quiet(helper.pointer_facts, self.json_file("five.json", dict(
            good, patches=[self.patch(f"0.1.{n}") for n in range(40, 45)])), "macos-arm64")

    def test_pointers_are_only_written_with_good_patches(self):
        release = self.json_file("release.json", self.release_document())
        big = dict(self.release_document(), size=3 << 30)
        out = self.folder / "latest.json"
        quiet(helper.pointer, release, "-", self.json_file("p.json", [self.patch("0.1.49", size=1234)]), str(out))
        for document, patches in ((self.release_document(), [self.patch("0.1.49", size=1235)]),
                                  (big, [self.patch("0.1.49", size=(2 << 30) + 1)]),
                                  (self.release_document(), []),
                                  (self.release_document(), [self.patch("0.1.50")])):
            with self.assertRaises(helper.Failure, msg=repr(patches)):
                helper.pointer(self.json_file("r.json", document), "-", self.json_file("p.json", patches), str(out))
        lines = self.folder / "bad.txt"
        for text in ("", "0.1.49 x 100\n", f"0.1.49 {helper.patch_file('0.1.50', 'macos-arm64', '0.1.49')} -1 {SHA}\n"):
            lines.write_text(text)
            with self.assertRaises(helper.Failure, msg=repr(text)):
                helper.patch_list("0.1.50", "macos-arm64", str(lines), str(self.folder / "p.json"))

    def test_patches_are_made_from_the_newest_published_versions(self):
        candidates = ("0.1.58", "0.1.55", "0.1.59", "0.1.54", "0.1.60", "0.1.61", "0.1.58", "0.1.57")
        self.assertEqual(quiet(helper.patch_sources, "0.1.55", "0.1.60", *candidates).split(),
                         ["0.1.59", "0.1.58", "0.1.57"])
        self.assertEqual(quiet(helper.patch_sources, "0.1.58", "0.1.60", *candidates).split(), ["0.1.59", "0.1.58"])
        self.assertEqual(quiet(helper.patch_sources, "0.1.9", "0.2.0", "0.1.9", "0.1.10").split(),
                         ["0.1.10", "0.1.9"])
        self.assertEqual(quiet(helper.patch_sources, "0.1.55", "0.1.55", *candidates), "")
        self.assertEqual(quiet(helper.patch_sources, "-", "0.1.60", *candidates), "")
        self.assertEqual(quiet(helper.patch_sources, "0.1.55", "0.1.60"), "")
        for arguments in (("0.1.55", "0.1.60", "0.1.56", "latest"), ("0.1", "0.1.60"), ("0.1.55", "x")):
            with self.assertRaises(helper.Failure, msg=repr(arguments)):
                quiet(helper.patch_sources, *arguments)

    def test_only_app_release_tags_in_range_are_asked(self):
        tags = ("v0.1.54", "linux-image-20261021-2638", "v0.1.56", "v0.1.9", "v0.1.10", "0.1.57", "v01.1.57",
                "v0.1", "v0.1.57", "v0.1.60", "v0.1.55", "v0.1.56")
        self.assertEqual(quiet(helper.patch_tags, "0.1.9", "0.1.60", *tags).split(),
                         ["v0.1.57", "v0.1.56", "v0.1.55", "v0.1.54", "v0.1.10", "v0.1.9"])
        self.assertEqual(quiet(helper.patch_tags, "0.1.55", "0.1.57", *tags).split(), ["v0.1.56", "v0.1.55"])
        self.assertEqual(quiet(helper.patch_tags, "-", "0.1.60", *tags), "")
        self.assertEqual(quiet(helper.patch_tags, "0.1.55", "0.1.60"), "")
        with self.assertRaises(helper.Failure):
            quiet(helper.patch_tags, "0.1.x", "0.1.60", *tags)


class PatchRecipe(Folder):
    """The digest of what makes and checks patches, of a small tree of its own."""

    BOTH = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "scripts/release/patches.sh",
            "scripts/release/macos.sh", "scripts/release/lib.sh", "scripts/release/helper.py",
            "crates/cm-patch/Cargo.toml", "crates/cm-patch/src/main.rs")
    WINDOWS = ("scripts/windows/patch_package.py", "scripts/windows/package.py", "scripts/windows/installer.nsi",
               "scripts/windows/installer-text.nsh", "scripts/windows/wait-for-folder.ps1",
               "scripts/windows/release-public-key.bin", "apps/desktop/src-tauri/icons/icon.ico")

    def setUp(self):
        super().setUp()
        for name in self.BOTH + self.WINDOWS:
            self.write(name)

    def write(self, name, contents="as it was"):
        path = self.folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(contents)

    def recipe(self, platform, stand_in="0", root=None):
        return quiet(helper.patch_recipe, str(root or self.folder), platform, stand_in)

    def recipes(self, root=None):
        return tuple(self.recipe(platform, root=root) for platform in helper.PLATFORMS)

    def test_a_change_to_any_file_that_makes_or_checks_patches_is_another_recipe(self):
        mac, windows = self.recipes()
        for name in self.BOTH + self.WINDOWS:
            self.write(name, "changed")
            changed = self.recipes()
            self.assertNotEqual(changed[1], windows, name)
            # More files make and check Windows' patches; macOS' do not depend on those.
            self.assertEqual(changed[0] != mac, name in self.BOTH, name)
            self.write(name)
        self.assertEqual(self.recipes(), (mac, windows))

    def test_a_file_new_in_moved_in_or_gone_from_cm_patch_is_another_recipe(self):
        source = self.folder / "crates/cm-patch/src"
        seen = [self.recipes()]
        self.write("crates/cm-patch/src/codec/new.rs")
        seen.append(self.recipes())
        (source / "codec/new.rs").rename(source / "new.rs")
        seen.append(self.recipes())
        (source / "new.rs").unlink()
        (source / "main.rs").unlink()
        seen.append(self.recipes())
        for recipes in zip(*seen):
            self.assertEqual(len(set(recipes)), len(seen))

    def test_a_listed_file_that_is_missing_is_an_error(self):
        for name in self.BOTH[:-2] + self.WINDOWS:
            (self.folder / name).unlink()
            with self.assertRaisesRegex(helper.Failure, re.escape(name)):
                self.recipe("windows-x64")
            if name in self.BOTH:
                with self.assertRaisesRegex(helper.Failure, re.escape(name)):
                    self.recipe("macos-arm64")
            self.write(name)
        shutil.rmtree(self.folder / "crates/cm-patch")
        for platform in helper.PLATFORMS:
            with self.assertRaisesRegex(helper.Failure, "crates/cm-patch"):
                self.recipe(platform)

    def test_python_caches_and_other_files_do_not_count(self):
        before = self.recipes()
        for name in ("crates/cm-patch/__pycache__/a.pyc", "crates/cm-patch/src/__pycache__/b.pyc",
                     "scripts/windows/__pycache__/package.pyc", "crates/cm-patch/src/.DS_Store",
                     "crates/cm-daemon/src/main.rs", "release.sh"):
            self.write(name)
        self.assertEqual(self.recipes(), before)

    def test_the_same_files_in_another_folder_are_the_same_recipe(self):
        shutil.copytree(self.folder, self.folder / "elsewhere")
        self.assertEqual(self.recipes(self.folder / "elsewhere"), self.recipes())

    def test_each_platform_and_its_stand_ins_have_a_recipe_of_their_own(self):
        recipes = {self.recipe(platform, stand_in).strip() for platform in helper.PLATFORMS for stand_in in "01"}
        self.assertEqual(len(recipes), 4)
        self.assertTrue(all(helper.hex_digest(recipe, 64) for recipe in recipes), recipes)
        for arguments in (("linux", "0"), ("macos-arm64", ""), ("macos-arm64", "2")):
            with self.assertRaises(helper.Failure, msg=repr(arguments)):
                self.recipe(*arguments)


class PatchTools(unittest.TestCase):
    """The recipe's lists against what the repository's own files say a patch is made from."""

    def test_every_file_a_windows_patch_is_built_from_is_in_the_recipe(self):
        scripts = [name for name in helper.WINDOWS_PATCH_TOOLS if name.endswith((".py", ".nsi", ".nsh", ".ps1"))]
        # package.py names more, for the full setup program.
        scripts.remove("scripts/windows/package.py")
        text = "\n".join((ROOT / name).read_text(encoding="utf-8") for name in scripts)
        named = {f"scripts/windows/{path.name}" for path in (ROOT / "scripts/windows").iterdir()
                 if re.search(rf"(?<![\w.-]){re.escape(path.name)}(?![\w-])", text)}
        # Run from the installed release, not packed into the patch.
        self.assertEqual(named - set(helper.WINDOWS_PATCH_TOOLS), {"scripts/windows/install-runtime.ps1"})

    def test_every_crate_of_the_repository_in_cm_patch_is_in_the_recipe(self):
        entries, used, own = {}, ["cm-patch"], set()
        for entry in (ROOT / "Cargo.lock").read_text(encoding="utf-8").split("[[package]]\n")[1:]:
            entries.setdefault(re.search(r'^name = "(.+)"$', entry, re.M)[1], []).append(entry)
        for name in used:
            for entry in entries.pop(name, []):
                used += re.findall(r'^ "([^" ]+)', entry, re.M)
                if not re.search("^source = ", entry, re.M):
                    own.add(f"crates/{name}")
        self.assertIn("zstd", used)
        self.assertIn("crates/cm-patch", own)
        self.assertEqual(own - set(helper.PATCH_TOOLS), set())


class PatchRecords(Folder):
    """The record of a patch that passed every check, and what a later run finds changed."""

    KIND = "its record is of another kind"
    SOURCE = "the published 0.1.49 is not the file it was made from"
    TARGET = "0.1.50 was built again since"
    RECIPE = "what makes and checks patches has changed since"
    SIZE = "its size is not the one that was checked"
    SHA256 = "its SHA-256 is not the one that was checked"
    OTHER = "its record does not describe it"

    def setUp(self):
        super().setUp()
        self.patch = self.folder / helper.patch_file("0.1.50", "macos-arm64", "0.1.49")
        self.patch.write_bytes(b"a patch")
        self.payload = self.folder / "payload.json"
        self.made = {"patch": str(self.patch), "platform": "macos-arm64", "source": "0.1.49", "text": "0.1.50",
                     "made_from": f"Claude-Manager-0.1.49-macos-arm64.zip 900 {'11' * 32}",
                     "leads_to": f"Claude-Manager-0.1.50-macos-arm64.zip 1234 {SHA}", "recipe": "22" * 32}
        helper.patch_record(*self.made.values(), "2026-12-22T01:02:03Z", str(self.payload))
        self.record = json.loads(self.payload.read_bytes())

    def why(self, record, **now):
        """What does not match when a run would make the patch with `now`."""
        said = quiet(helper.patch_fits, self.json_file("record.json", record), *dict(self.made, **now).values())
        self.assertRegex(said, r"\Adiffers [^\n]+\n\Z")
        return said[len("differs "):-1].split("; ")

    def test_a_record_names_the_patch_both_releases_and_the_recipe(self):
        digest = hashlib.sha256(b"a patch").hexdigest()
        expected = ('{"typ":"checked-patch","v":1,"platform":"macos-arm64","from":"0.1.49","version":"0.1.50",'
                    '"file":"Claude-Manager-0.1.50-macos-arm64-from-0.1.49.cmpatch","size":7,"sha256":"' + digest + '",'
                    '"source":{"file":"Claude-Manager-0.1.49-macos-arm64.zip","size":900,"sha256":"' + "11" * 32 + '"},'
                    '"target":{"file":"Claude-Manager-0.1.50-macos-arm64.zip","size":1234,"sha256":"' + SHA + '"},'
                    '"recipe":"' + "22" * 32 + '","checkedAt":"2026-12-22T01:02:03Z"}')
        self.assertEqual(self.payload.read_bytes(), expected.encode())
        self.assertEqual(quiet(helper.patch_fits, str(self.payload), *self.made.values()),
                         f"fits 7 {digest} 2026-12-22T01:02:03Z\n")

    def test_a_record_needs_the_time_of_the_check(self):
        for checked in ("", "yesterday", "2026-12-22"):
            with self.assertRaises(helper.Failure, msg=checked):
                helper.patch_record(*self.made.values(), checked, str(self.folder / "none"))
        self.assertFalse((self.folder / "none").exists())

    def test_each_difference_has_words_of_its_own(self):
        source, target = self.made["made_from"], self.made["leads_to"]
        for now, why in (({"made_from": source.replace("11" * 32, "33" * 32)}, self.SOURCE),
                         ({"made_from": source.replace(" 900 ", " 901 ")}, self.SOURCE),
                         ({"leads_to": target.replace(SHA, "33" * 32)}, self.TARGET),
                         ({"leads_to": target.replace(" 1234 ", " 1235 ")}, self.TARGET),
                         ({"recipe": "33" * 32}, self.RECIPE)):
            self.assertEqual(self.why(self.record, **now), [why], now)
        self.assertEqual(self.why(dict(self.record, typ="release")), [self.KIND])
        for contents, why in ((b"a patch.", [self.SIZE, self.SHA256]), (b"a patcH", [self.SHA256]),
                              (b"", [self.SIZE, self.SHA256])):
            self.patch.write_bytes(contents)
            self.assertEqual(self.why(self.record), why, contents)

    def test_every_difference_is_said_once(self):
        record, now = dict(self.record, typ="release"), {"made_from": f"a 1 {SHA}", "leads_to": f"b 1 {SHA}"}
        self.assertCountEqual(self.why(record, **now), [self.KIND, self.SOURCE, self.TARGET])
        self.patch.write_bytes(b"another patch")
        self.assertCountEqual(self.why(self.record, recipe="33" * 32), [self.RECIPE, self.SIZE, self.SHA256])
        self.assertCountEqual(self.why(record, **now, recipe="33" * 32),
                              [self.KIND, self.SOURCE, self.TARGET, self.RECIPE, self.SIZE, self.SHA256])

    def test_a_record_that_says_anything_else_does_not_describe_the_patch(self):
        for change in ({"v": 2}, {"platform": "windows-x64"}, {"from": "0.1.48"}, {"version": "0.1.51"},
                       {"file": "Claude-Manager-0.1.50-macos-arm64-from-0.1.48.cmpatch"}, {"extra": 1},
                       {"checkedAt": "yesterday"}, {"checkedAt": None}):
            self.assertEqual(self.why(dict(self.record, **change)), [self.OTHER], change)
        for field in ("v", "file", "checkedAt"):
            self.assertEqual(self.why({name: value for name, value in self.record.items() if name != field}),
                             [self.OTHER], field)

    def test_what_is_no_record_never_fits(self):
        for document in ({}, [], None, "fits"):
            self.assertCountEqual(self.why(document), [self.KIND, self.SOURCE, self.TARGET, self.RECIPE, self.SIZE,
                                                       self.SHA256])
        self.payload.write_bytes(self.payload.read_bytes()[:-1])
        with self.assertRaises(helper.Failure):
            quiet(helper.patch_fits, str(self.payload), *self.made.values())


@unittest.skipUnless(has_openssl3(), "needs OpenSSL 3")
class Signatures(Folder):
    """The steps release.sh takes with OpenSSL, against a throwaway key."""

    def openssl(self, *arguments):
        subprocess.run([OPENSSL, *arguments], check=True, capture_output=True)

    def test_an_envelope_verifies_with_the_trusted_key_it_names(self):
        key = self.folder / "key.pem"
        self.openssl("genpkey", "-algorithm", "ed25519", "-out", str(key))
        self.openssl("pkey", "-in", str(key), "-pubout", "-outform", "DER", "-out", str(self.folder / "public.der"))
        raw = (self.folder / "public.der").read_bytes()[12:]
        keys = f"{helper.key_id(raw)} {helper.encode(raw)}"
        printed = quiet(helper.signer, str(self.folder / "public.der"), keys)
        signer = printed.split()[0]
        self.assertEqual(signer, hashlib.sha256(raw).hexdigest()[:16])

        payload = self.folder / "payload.json"
        payload.write_bytes(helper.canonical({"v": 1, "typ": "latest", "notes": {"zh-TW": "說明"}}))
        self.openssl("pkeyutl", "-sign", "-rawin", "-inkey", str(key), "-in", str(payload),
                     "-out", str(self.folder / "signature"))
        envelope = self.folder / "latest.json"
        helper.envelope(str(payload), str(self.folder / "signature"), signer, str(envelope))
        document = json.loads(envelope.read_text())
        self.assertEqual(set(document), {"payload", "signature", "keyId"})
        self.assertNotIn("=", document["payload"] + document["signature"])
        self.assertEqual(base64.urlsafe_b64decode(document["payload"] + "=" * (-len(document["payload"]) % 4)),
                         payload.read_bytes())

        self.assertEqual(quiet(helper.unpack, str(envelope), str(self.folder / "p"), str(self.folder / "s")).strip(),
                         signer)
        helper.public_der(keys, signer, str(self.folder / "trusted.der"))
        self.openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER", "-inkey",
                     str(self.folder / "trusted.der"), "-in", str(self.folder / "p"), "-sigfile", str(self.folder / "s"))
        (self.folder / "p").write_bytes(payload.read_bytes().replace(b'"v":1', b'"v":2'))
        with self.assertRaises(subprocess.CalledProcessError):
            self.openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER", "-inkey",
                         str(self.folder / "trusted.der"), "-in", str(self.folder / "p"),
                         "-sigfile", str(self.folder / "s"))
        with self.assertRaises(helper.Failure):
            helper.public_der(keys, "0" * 16, str(self.folder / "other.der"))

    def test_the_signing_key_must_be_one_the_app_trusts(self):
        der = self.folder / "public.der"
        der.write_bytes(helper.SPKI + bytes(32))
        other = bytes(range(32))
        with self.assertRaises(helper.Failure):
            helper.signer(str(der), f"{helper.key_id(other)} {helper.encode(other)}")


class Keys(Folder):
    def test_the_private_key_is_a_private_file_outside_the_repository(self):
        key = self.folder / "key.pem"
        key.write_text("x")
        key.chmod(0o600)
        helper.private_file(str(key), "the key", str(ROOT))
        key.chmod(0o644)
        with self.assertRaises(helper.Failure):
            helper.private_file(str(key), "the key", str(ROOT))
        key.chmod(0o600)
        link = self.folder / "link.pem"
        link.symlink_to(key)
        with self.assertRaises(helper.Failure):
            helper.private_file(str(link), "the key", str(ROOT))
        with self.assertRaises(helper.Failure):
            helper.private_file(str(key), "the key", str(self.folder))
        with self.assertRaises(helper.Failure):
            helper.private_file(str(self.folder / "missing.pem"), "the key", str(ROOT))

    def test_trusted_keys_name_themselves(self):
        raw = bytes(range(32))
        self.assertEqual(helper.trusted(f"# comment\n{helper.key_id(raw)} {helper.encode(raw)}\n"),
                         {helper.key_id(raw): raw})
        for bad in ("", f"{'0' * 16} {helper.encode(raw)}", f"{helper.key_id(raw)} {helper.encode(raw[:31])}"):
            with self.assertRaises(helper.Failure):
                helper.trusted(bad)


class GitHub(Folder):
    def releases(self, *found):
        path = self.folder / "releases.json"
        path.write_text("".join(json.dumps(item) + "\n" for item in found))
        return str(path)

    def test_a_release_may_only_reuse_its_own_draft(self):
        self.assertEqual(quiet(helper.release_state, self.releases(), COMMIT).strip(), "none")
        draft = {"draft": True, "target_commitish": COMMIT, "html_url": "u"}
        self.assertEqual(quiet(helper.release_state, self.releases(draft), COMMIT).strip(), "draft")
        self.assertEqual(quiet(helper.release_state, self.releases(dict(draft, target_commitish="main")), "-").strip(),
                         "draft")
        for found in ([dict(draft, draft=False)], [dict(draft, target_commitish="d" * 40)], [draft, draft]):
            with self.assertRaises(helper.Failure):
                quiet(helper.release_state, self.releases(*found), COMMIT)

    def check(self, assets, draft=True, target=COMMIT, state="draft", commit=COMMIT):
        view = self.json_file("view.json", {"assets": assets, "isDraft": draft, "targetCommitish": target})
        expected = self.folder / "expected"
        expected.write_text(f"a.zip 10 {SHA}\nSHA256SUMS 3 {'cd' * 32}\n")
        helper.check_release(view, str(expected), state, commit)

    def test_github_must_hold_exactly_the_files_sent(self):
        good = [{"name": "a.zip", "size": 10, "digest": "sha256:" + SHA, "state": "uploaded"},
                {"name": "SHA256SUMS", "size": 3, "digest": "sha256:" + "cd" * 32, "state": "uploaded"}]
        self.check(good)
        self.check(good, draft=False, state="published")
        self.check(good, target="main", commit="-")
        bad = [good[:1], good + [dict(good[0], name="b.zip")], [dict(good[0], size=11), good[1]],
               [dict(good[0], digest=None), good[1]], [dict(good[0], digest="sha256:" + "00" * 32), good[1]],
               [dict(good[0], state="starter"), good[1]], good + [good[0]]]
        for assets in bad:
            with self.assertRaises(helper.Failure, msg=repr(assets)):
                self.check(assets)
        with self.assertRaises(helper.Failure):
            self.check(good, draft=False)
        with self.assertRaises(helper.Failure):
            self.check(good, target="main")


class Images(Folder):
    def archive(self, entries):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w", format=tarfile.GNU_FORMAT) as archive:
            for name, content in entries:
                info = tarfile.TarInfo(name)
                info.size = len(content)
                archive.addfile(info, io.BytesIO(content))
        path = self.folder / "image.tar.xz"
        path.write_bytes(lzma.compress(data.getvalue()))
        return str(path)

    def test_the_disk_digest_is_of_the_top_level_disk_raw(self):
        disk = os.urandom(3000) + bytes(70000)
        for name in ("disk.raw", "./disk.raw"):
            archive = self.archive([("./README", b"x"), ("sub/disk.raw", b"no"), (name, disk)])
            self.assertEqual(quiet(helper.raw_sha512, archive).split(),
                             [hashlib.sha512(disk).hexdigest(), str(len(disk))])
        for entries in ([("README", b"x")], [("disk.raw", b"a"), ("./disk.raw", b"b")], [("../disk.raw", b"a")]):
            with self.assertRaises(helper.Failure, msg=repr(entries)):
                quiet(helper.raw_sha512, self.archive(entries))
        broken = self.folder / "broken.tar.xz"
        broken.write_bytes(b"not xz")
        with self.assertRaises(helper.Failure):
            quiet(helper.raw_sha512, str(broken))

    def test_debian_sums_name_exactly_one_digest(self):
        sums = self.folder / "SHA512SUMS"
        a, b = "1" * 128, "2" * 128
        sums.write_text(f"{a}  image.tar.xz\n{b} *image.raw\n{a}  image.tar.xz.extra\n{b}  dup\n{a}  dup\n")
        self.assertEqual(quiet(helper.sums, str(sums), "image.tar.xz").strip(), a)
        self.assertEqual(quiet(helper.sums, str(sums), "image.raw").strip(), b)
        for name in ("missing", "dup", "image"):
            with self.assertRaises(helper.Failure):
                quiet(helper.sums, str(sums), name)

    def test_the_package_locks_pin_one_image(self):
        pins = [quiet(helper.pin, str(ROOT / f"scripts/linux-packages/{arch}.json"), arch).split()
                for arch in ("arm64", "amd64")]
        self.assertEqual([pin[0] for pin in pins], ["trixie", "trixie"])
        self.assertEqual([pin[1] for pin in pins], ["debian-13-genericcloud-arm64", "debian-13-genericcloud-amd64"])
        self.assertEqual(pins[0][2], pins[1][2])
        with self.assertRaises(helper.Failure):
            quiet(helper.pin, str(ROOT / "scripts/linux-packages/arm64.json"), "amd64")

    def manifest(self, **changes):
        url = "https://github.com/zoefix/claude-manager/releases/download/linux-image-20261021-2638/x.tar.xz"
        arguments = dict(platform="macos-arm64", text="20261021-2638", image_version="20261021-2638",
                         release="trixie", image_name="debian-13-genericcloud-arm64", url=url, size="214468324",
                         sha512="3" * 128, raw="4" * 128, issued="2026-11-28T00:00:00Z")
        arguments.update(changes)
        out = self.folder / "components.json"
        helper.components(*arguments.values(), str(out))
        return str(out), arguments

    def test_a_components_manifest_is_the_servers_typed_components(self):
        path, arguments = self.manifest()
        document = json.loads(Path(path).read_bytes())
        self.assertEqual(list(document), ["v", "typ", "platform", "version", "components", "issuedAt"])
        self.assertEqual(document["typ"], "components")
        self.assertEqual(document["components"], [{
            "id": "linux-base", "kind": "linux-image", "version": "20261021-2638", "url": arguments["url"],
            "size": 214468324, "sha512": "3" * 128, "rawSha512": "4" * 128, "archive": "tar.xz",
            "release": "trixie", "imageName": "debian-13-genericcloud-arm64"}])
        self.assertNotIn(b" ", Path(path).read_bytes())
        expected = (arguments["platform"], arguments["text"], arguments["url"], arguments["size"],
                    arguments["sha512"], arguments["raw"])
        self.assertEqual(quiet(helper.check_components, path, *expected).split(),
                         ["20261021-2638", arguments["url"]])
        for wrong in ((dict(zip(("platform",), ("windows-x64",)))), {"url": arguments["url"] + "x"},
                      {"size": "1"}, {"raw": "5" * 128}, {"text": "20261021-2639"}):
            changed = dict(zip(("platform", "text", "url", "size", "sha512", "raw"), expected), **wrong)
            with self.assertRaises(helper.Failure, msg=repr(wrong)):
                quiet(helper.check_components, path, *changed.values())

    def test_a_release_only_needs_the_pinned_image_from_its_own_release(self):
        releases = "https://github.com/zoefix/claude-manager/releases"
        url = f"{releases}/download/linux-image-20261021-2638/debian-13-genericcloud-arm64-20261021-2638.tar.xz"
        path, arguments = self.manifest(url=url)
        self.assertEqual(quiet(helper.pinned_components, path, "macos-arm64", "20261021-2638", releases).split(),
                         ["debian-13-genericcloud-arm64-20261021-2638.tar.xz", "214468324"])
        for wrong in ({"text": "20261021-2639"}, {"releases": "https://github.com/someone/else/releases"},
                      {"platform": "windows-x64"}):
            given = dict({"platform": "macos-arm64", "text": "20261021-2638", "releases": releases}, **wrong)
            with self.assertRaises(helper.Failure, msg=repr(wrong)):
                quiet(helper.pinned_components, path, given["platform"], given["text"], given["releases"])
        elsewhere, _ = self.manifest(url=f"{releases}/download/linux-image-20261021-2637/a.tar.xz")
        with self.assertRaises(helper.Failure):
            quiet(helper.pinned_components, elsewhere, "macos-arm64", "20261021-2638", releases)
        other, _ = self.manifest(image_version="20261021-2637", url=url)
        with self.assertRaises(helper.Failure):
            quiet(helper.pinned_components, other, "macos-arm64", "20261021-2638", releases)

    def test_the_app_refuses_manifests_that_are_not_exactly_right(self):
        path, arguments = self.manifest()
        expected = (arguments["platform"], arguments["text"], arguments["url"], arguments["size"],
                    arguments["sha512"], arguments["raw"])
        good = json.loads(Path(path).read_bytes())
        image = good["components"][0]
        variants = [dict(good, typ="manifest"), dict(good, v=True), dict(good, issuedAt="now"),
                    dict(good, extra=1), dict(good, components=[image, image]), dict(good, components={}),
                    dict(good, components=[dict(image, url="http://example.com/x")]),
                    dict(good, components=[dict(image, url="https://user@example.com/x")]),
                    dict(good, components=[dict(image, size=5 << 30)]),
                    dict(good, components=[dict(image, version="latest")])]
        for variant in variants:
            with self.assertRaises(helper.Failure, msg=repr(variant)):
                quiet(helper.check_components, self.json_file("bad.json", variant), *expected)


class CommandLine(unittest.TestCase):
    def test_failures_are_one_line_named_after_the_script(self):
        result = subprocess.run([sys.executable, "-I", str(Path(helper.__file__)), "older", "0.2.0", "0.1.0"],
                                capture_output=True, text=True, env=dict(os.environ, CM_RELEASE_PROG="release.sh"))
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stderr, "release.sh: 0.1.0 is not newer than 0.2.0\n")
        result = subprocess.run([sys.executable, "-I", str(Path(helper.__file__)), "nonsense"],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)


if __name__ == "__main__":
    unittest.main()
