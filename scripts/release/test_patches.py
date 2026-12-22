"""scripts/release/patches.sh, run in bash as release.sh sources it."""

import functools
import http.server
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
from types import SimpleNamespace
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helper  # noqa: E402
from test_helper import OPENSSL, has_openssl3  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
VERSION = "0.1.67"
MAC, WINDOWS = helper.PLATFORMS

PRELUDE = """
set -euo pipefail
root=$1 tmp=$2 publishing=$3
prog=test dry_run=0 commit="" reuse=1 version=0.1.56 artifacts=$tmp/artifacts target_dir=$tmp/target
source "$root/scripts/release/lib.sh"
source "$root/scripts/release/patches.sh"
"""

# release.sh around the patches. The published releases are served from 127.0.0.1; only their list and
# what makes a patch are stand-ins, which note each call. No two patches they make are the same, as no
# two of Windows' are.
STAND_INS = """
artifacts=$folder/artifacts out=$folder/artifacts/$version target_dir=$folder/target
download_base=$site curl_proto="=http"
eval "$(sed -n '/^artifact_name() {/,/^}/p' "$root/release.sh")"
github() { ls "$folder/site/download"; }
build_patch_tool() { echo "$FUNCNAME" >>"$tmp/calls"; }
build_windows_patch_tool() { echo "$FUNCNAME" >>"$tmp/calls"; }
make_patch() {
    echo "make_patch $1 $2" >>"$tmp/calls"
    echo "${tmp##*/}: $1 from $2, $(py file-facts "$3") to $(py file-facts "$4")" >"$5"
}
"""
RELEASE = """
trap patch_cleanup EXIT
open_release_key
for target in $targets; do
    echo "$(py file-facts "$out/$(artifact_name "$target")") $signing_id" >"$tmp/checked-$target"
    release_patches "$target"
done
"""


def bash(script, folder, publishing=0, root=ROOT):
    return subprocess.run(["bash", "-c", PRELUDE + script, "test", str(root), str(folder), str(publishing)],
                          capture_output=True, text=True, env=dict(os.environ, no_proxy="127.0.0.1"))


def facts(path):
    return f"{path.stat().st_size} {helper.digests(path)[0]}"


def new_key(path):
    """A throwaway signing key, with its id and the list that trusts it."""
    subprocess.run([OPENSSL, "genpkey", "-algorithm", "ed25519", "-out", str(path)], check=True, capture_output=True)
    path.chmod(0o600)
    raw = subprocess.run([OPENSSL, "pkey", "-in", str(path), "-pubout", "-outform", "DER"], check=True,
                         capture_output=True).stdout[12:]
    return SimpleNamespace(path=path, id=helper.key_id(raw), trusted=f"{helper.key_id(raw)} {helper.encode(raw)}")


class Downloads(http.server.SimpleHTTPRequestHandler):
    """The published files, in GitHub's place; notes which are asked for."""

    def do_GET(self):
        self.server.asked.append(self.path.rsplit("/", 1)[-1])
        super().do_GET()

    def log_message(self, *arguments):
        pass


class PatchScript(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.folder)])
        self.addCleanup(subprocess.run, ["chmod", "-R", "u+w", str(self.folder)], capture_output=True)

    def test_read_only_folders_of_an_unpacked_app_are_removed(self):
        tree = self.folder / "work"
        (tree / "App.app/Contents/Locked").mkdir(parents=True)
        (tree / "App.app/Contents/Locked/file").write_text("x")
        (tree / "App.app/Contents/Locked/file").chmod(0o444)
        (tree / "App.app/Contents/Locked").chmod(0o555)
        result = bash('remove_tree "$tmp/work"; echo removed', self.folder)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "removed")
        self.assertFalse(tree.exists())

    def missing_download(self, publishing):
        script = """
download_base=https://127.0.0.1:9/releases
patch_scratch=$tmp/scratch
mkdir -p "$patch_scratch"
printf 'Claude-Manager-0.1.55-macos-arm64.zip 10 %s\\n' "$(printf 'ab%.0s' {1..32})" \\
    >"$tmp/patch-source-macos-arm64-0.1.55"
source_artifact macos-arm64 0.1.55
echo "patch_old=[$patch_old]"
"""
        return bash(script, self.folder, publishing)

    def test_a_build_that_does_not_publish_goes_on_without_a_patch_it_cannot_download(self):
        result = self.missing_download(publishing=0)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "patch_old=[]")
        self.assertIn("note: could not download", result.stderr)

    def test_publishing_stops_when_a_patch_cannot_be_made(self):
        result = self.missing_download(publishing=1)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("patch_old=", result.stdout)
        self.assertIn("could not download", result.stderr)

    def sources(self, platform, version):
        """What patches to `version` are made from once 0.1.53 to 0.1.67, 0.1.99 and 0.1.100 are published."""
        script = """
tag_pointer() { echo "${1#v} file 1 digest"; }
choose_patch_sources "$platform"
cat "$tmp/patch-sources-$platform"
"""
        tags = " ".join(f"v0.1.{patch}" for patch in [*range(53, 68), 99, 100])
        result = bash(f"platform={platform} version={version} CM_RELEASE_PATCH_TAGS='{tags}'" + script, self.folder)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.split()

    def test_mac_patches_start_from_the_three_newest_releases_whose_app_applies_them(self):
        self.assertEqual(self.sources("macos-arm64", "0.1.63"), ["0.1.62", "0.1.61", "0.1.60"])
        self.assertEqual(self.sources("macos-arm64", "0.1.56"), ["0.1.55"])

    def test_windows_patches_never_start_from_a_release_with_the_browser_core(self):
        for version, wanted in [("0.1.62", []), ("0.1.63", []), ("0.1.64", ["0.1.63"]),
                                ("0.1.65", ["0.1.64", "0.1.63"]), ("0.1.68", ["0.1.67", "0.1.66", "0.1.65"]),
                                ("0.1.101", ["0.1.100", "0.1.99", "0.1.67"])]:
            self.assertEqual(self.sources("windows-x64", version), wanted, version)


@unittest.skipUnless(has_openssl3(), "needs OpenSSL 3")
class EarlierPatches(unittest.TestCase):
    """What a run does with the patches from 0.1.64 and 0.1.65 to 0.1.67 that an earlier run left in $out,
    for both platforms."""

    SOURCES = ("0.1.65", "0.1.64")
    UNSIGNED = "its record is not one signed with a release key"
    SHA256 = "its SHA-256 is not the one that was checked"
    CHANGED = f"its size is not the one that was checked; {SHA256}"
    RECIPE = "what makes and checks patches has changed since"
    COMMIT = "c0" * 20

    @classmethod
    def setUpClass(cls):
        cls.shared = Path(tempfile.mkdtemp())
        cls.addClassCleanup(shutil.rmtree, cls.shared)
        cls.key, cls.stranger = new_key(cls.shared / "release.pem"), new_key(cls.shared / "stranger.pem")

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.site, self.out = self.folder / "site/download", self.folder / "artifacts" / VERSION
        self.server = socketserver.ThreadingTCPServer(
            ("127.0.0.1", 0), functools.partial(Downloads, directory=str(self.site.parent)))
        self.addCleanup(self.server.server_close)
        self.server.asked = []
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()
        self.addCleanup(self.server.shutdown)
        # The earlier run is the same for every test: made once, then copied.
        earlier = self.shared / "earlier"
        if not earlier.exists():
            for source in self.SOURCES:
                self.publish(source)
            self.build()
            run = self.release(MAC, WINDOWS)
            self.assertEqual(run.code, 0, run.said)
            shutil.copytree(self.folder, earlier)
        else:
            shutil.copytree(earlier, self.folder, dirs_exist_ok=True)
        self.before = self.files()

    def sign(self, payload, out, key=None, named=None):
        """The envelope of `payload` signed with `key`, naming the id of `named`."""
        key = key or self.key
        signed, signature = self.folder / "payload", self.folder / "signature"
        signed.write_bytes(payload)
        subprocess.run([OPENSSL, "pkeyutl", "-sign", "-rawin", "-inkey", str(key.path), "-in", str(signed),
                        "-out", str(signature)], check=True, capture_output=True)
        helper.envelope(str(signed), str(signature), (named or key).id, str(out))

    def publish(self, version, filling="."):
        """Publishes `version`; another `filling` makes other files of the same size."""
        release, pointer = self.folder / "release.json", self.folder / "pointer.json"
        (self.site / f"v{version}").mkdir(parents=True, exist_ok=True)
        for platform in helper.PLATFORMS:
            artifact = self.published(version, platform)
            artifact.write_text(artifact.name.ljust(1000, filling))
            helper.payload(version, platform, str(artifact), "2026-12-01T00:00:00Z", str(release))
            helper.pointer(str(release), "-", str(pointer))
            self.sign(pointer.read_bytes(), self.pointer(version, platform))

    def published(self, version, platform=MAC):
        return self.site / f"v{version}" / helper.artifact_name(version, platform)

    def pointer(self, version, platform=MAC):
        return self.site / f"v{version}" / f"latest-{platform}.json"

    def build(self, filling="."):
        """Builds the new release, whose files are 1000 bytes."""
        self.out.mkdir(parents=True, exist_ok=True)
        for platform in helper.PLATFORMS:
            name = helper.artifact_name(VERSION, platform)
            (self.out / name).write_text(name.ljust(1000, filling))

    def patch(self, source, platform=MAC):
        return self.out / helper.patch_file(VERSION, platform, source)

    def record(self, source, platform=MAC):
        return self.out / f"{self.patch(source, platform).name}.checked.json"

    def both(self, source, platform=MAC):
        return {self.patch(source, platform).name, self.record(source, platform).name}

    def files(self):
        return {path.name: path.read_bytes() for path in self.out.iterdir()}

    def changed(self):
        """The names in $out that are new, gone or other files since the earlier run."""
        after = self.files()
        return {name for name in {*self.before, *after} if self.before.get(name) != after.get(name)}

    def put_back(self, source):
        """The earlier run's patch from `source` and its record."""
        for name in self.both(source):
            (self.out / name).write_bytes(self.before[name])

    def lists(self, tmp):
        return {path.name: path.read_text() for path in tmp.glob("patches-*")}

    def release(self, *targets, script="", key=None, root=ROOT, publishing=0, dry_run=0, fake=0, commit="", reuse=1):
        """One more run, a new process with a new $tmp, for `targets` (macOS' when none is given);
        `script` replaces stand-ins or steps."""
        tmp = self.folder / f"run-{len(list(self.folder.glob('run-*')))}"
        tmp.mkdir()
        self.server.asked.clear()
        settings = {"folder": self.folder, "site": f"http://127.0.0.1:{self.server.server_address[1]}",
                    "version": VERSION, "targets": " ".join(targets or [MAC]), "dry_run": dry_run, "fake": fake,
                    "commit": commit, "reuse": reuse,
                    "openssl": OPENSSL, "release_key": (key or self.key).path, "trusted_keys": self.key.trusted}
        settings = "".join(f"{name}={shlex.quote(str(value))}\n" for name, value in settings.items())
        result = bash(settings + STAND_INS + script + RELEASE, tmp, publishing, root)
        calls = (tmp / "calls").read_text().splitlines() if (tmp / "calls").exists() else []
        return SimpleNamespace(
            code=result.returncode, said=result.stderr, calls=calls, lists=self.lists(tmp),
            made=[call[len("make_patch "):] for call in calls if call.startswith("make_patch ")],
            again=re.findall(r"^note: the patch from (\S+) is made again: (.+)$", result.stderr, re.M),
            fetched=[name for name in self.server.asked if not name.startswith("latest-")])

    def assert_listed(self, run, *sources, platform=MAC):
        """The run went on to the end and lists the patches from exactly `sources`, as they are in $out,
        each beside its record."""
        self.assertEqual(run.code, 0, run.said)
        patches = [self.patch(source, platform) for source in sources]
        lines = [f"{source} {patch.name} {facts(patch)}" for source, patch in zip(sources, patches)]
        self.assertEqual(run.lists[f"patches-{platform}.txt"], "".join(f"{line}\n" for line in lines))
        listed = json.loads(run.lists.get(f"patches-{platform}.json", "[]"))
        self.assertEqual([" ".join(str(patch[field]) for field in helper.PATCH_FIELDS) for patch in listed], lines)
        self.assertTrue(all(self.record(source, platform).is_file() for source in sources))

    # ---- used as they are ----

    def test_a_second_run_does_not_make_the_patches_again(self):
        run = self.release(MAC, WINDOWS)
        for platform in helper.PLATFORMS:
            self.assert_listed(run, *self.SOURCES, platform=platform)
            for source in self.SOURCES:
                self.assertIn(self.record(source, platform).name, self.before)
                self.assertRegex(run.said, rf"  {self.patch(source, platform).name}: checked \S+Z, used as it is\n")
        self.assertEqual(self.changed(), set())
        self.assertEqual(run.lists, self.lists(self.folder / "run-0"))
        self.assertEqual((run.calls, run.fetched, run.again), ([], [], []))

    # ---- made again, and why ----

    def test_a_patch_is_made_again_when_the_release_it_is_from_changed(self):
        self.publish("0.1.64", "x")
        run = self.release()
        self.assertEqual(run.again, [("0.1.64", "the published 0.1.64 is not the file it was made from")])
        self.assertEqual(run.made, [f"{MAC} 0.1.64"])
        self.assertIn(f"from 0.1.64, {facts(self.published('0.1.64'))} to ", self.patch("0.1.64").read_text())
        self.assertEqual(self.changed(), self.both("0.1.64"))
        self.assert_listed(run, *self.SOURCES)

    def test_a_patch_is_made_again_when_its_file_is_damaged(self):
        longer, other = self.patch("0.1.65"), self.patch("0.1.64")
        longer.write_bytes(longer.read_bytes() + b"\n")
        other.write_bytes(other.read_bytes()[:-1] + b" ")
        damaged = longer.read_bytes(), other.read_bytes()
        run = self.release()
        self.assertEqual(run.again, [("0.1.65", self.CHANGED), ("0.1.64", self.SHA256)])
        self.assertEqual(run.made, [f"{MAC} 0.1.65", f"{MAC} 0.1.64"])
        self.assertFalse({longer.read_bytes(), other.read_bytes()} & {*damaged})
        self.assert_listed(run, *self.SOURCES)

    def test_every_patch_is_made_again_when_the_release_it_leads_to_was_built_again(self):
        self.build("x")
        run = self.release()
        self.assertEqual(run.again, [(source, "0.1.67 was built again since") for source in self.SOURCES])
        self.assertEqual(run.made, [f"{MAC} {source}" for source in self.SOURCES])
        target = facts(self.out / helper.artifact_name(VERSION, MAC))
        for source in self.SOURCES:
            self.assertIn(f" to {target}\n", self.patch(source).read_text())
        self.assert_listed(run, *self.SOURCES)

    def test_patches_are_made_again_when_what_makes_or_checks_them_changed(self):
        tree = self.folder / "tree"
        for name in ("release.sh", *helper.PATCH_TOOLS, *helper.WINDOWS_PATCH_TOOLS):
            (tree / name).parent.mkdir(parents=True, exist_ok=True)
            (shutil.copytree if (ROOT / name).is_dir() else shutil.copyfile)(ROOT / name, tree / name)
        with (tree / "scripts/windows/installer.nsi").open("a") as script:
            script.write("\n")
        run = self.release(MAC, WINDOWS, root=tree)
        self.assertEqual(run.again, [(source, self.RECIPE) for source in self.SOURCES])
        self.assertEqual(run.made, [f"{WINDOWS} {source}" for source in self.SOURCES])
        for platform in helper.PLATFORMS:
            self.assert_listed(run, *self.SOURCES, platform=platform)

    def test_a_real_run_and_one_with_stand_ins_never_use_each_others_patches(self):
        for fake in (1, 0):
            run = self.release(script='zipinfo() { echo "$app_bundle/"; }\n', dry_run=fake, fake=fake)
            self.assertEqual(run.again, [(source, self.RECIPE) for source in self.SOURCES])
            self.assert_listed(run, *self.SOURCES)

    def test_a_patch_is_made_again_when_its_record_is_missing_or_was_changed(self):
        # The one from 0.1.65 is another file, which its record was changed to describe.
        patch, record = self.patch("0.1.65"), json.loads(self.record("0.1.65").read_text())
        patch.write_text("another patch")
        said = json.loads(helper.decode(record["payload"]))
        said.update(size=patch.stat().st_size, sha256=helper.digests(patch)[0])
        self.record("0.1.65").write_text(json.dumps(dict(record, payload=helper.encode(helper.canonical(said)))))
        self.record("0.1.64").unlink()
        run = self.release()
        self.assertEqual(run.again, [("0.1.65", self.UNSIGNED), ("0.1.64", "nothing says it was checked")])
        self.assertNotEqual(patch.read_text(), "another patch")
        self.assertEqual(self.changed(), self.both("0.1.65") | self.both("0.1.64"))
        self.assert_listed(run, *self.SOURCES)

    def test_a_patch_is_made_again_when_its_record_is_not_signed_with_the_release_key(self):
        # Signed with a stranger's, under its own name and under the release key's.
        for source, named in (("0.1.65", self.stranger), ("0.1.64", self.key)):
            payload = helper.decode(json.loads(self.record(source).read_text())["payload"])
            self.sign(payload, self.record(source), self.stranger, named)
        run = self.release()
        self.assertEqual(run.again, [(source, self.UNSIGNED) for source in self.SOURCES])
        self.assertEqual(self.changed(), self.both("0.1.65") | self.both("0.1.64"))
        self.assert_listed(run, *self.SOURCES)

    def test_a_patch_is_made_again_when_its_record_is_about_something_else(self):
        # Another document the release key signed, and another patch with its record under this one's name.
        shutil.copyfile(self.patch("0.1.65"), self.patch("0.1.64"))
        shutil.copyfile(self.record("0.1.65"), self.record("0.1.64"))
        shutil.copyfile(self.pointer("0.1.65"), self.record("0.1.65"))
        run = self.release()
        self.assertEqual([(source, why.split(";")[0]) for source, why in run.again],
                         [("0.1.65", "its record is of another kind"),
                          ("0.1.64", "the published 0.1.64 is not the file it was made from")])
        self.assertEqual(self.changed(), self.both("0.1.65") | self.both("0.1.64"))
        self.assert_listed(run, *self.SOURCES)

    # ---- --commit: what was tried goes out ----

    def test_publishing_stops_at_a_patch_that_does_not_fit_and_leaves_it_as_it_is(self):
        patch, record = self.patch("0.1.65"), self.record("0.1.65")
        another_recipe = ('eval "real_$(declare -f py)"\n'
                          'py() { if [[ $1 == patch-recipe ]]; then echo another; else real_py "$@"; fi; }\n')
        for spoil, script, why in ((lambda: patch.write_bytes(patch.read_bytes()[:-1] + b" "), "", self.SHA256),
                                   (lambda: patch.write_bytes(patch.read_bytes() + b"\n"), "", self.CHANGED),
                                   (lambda: None, another_recipe, self.RECIPE),
                                   (record.unlink, "", "nothing says it was checked")):
            self.put_back("0.1.65")
            spoil()
            left = self.files()
            run = self.release(script=script, publishing=1, commit=self.COMMIT)
            self.assertEqual(run.code, 1, run.said)
            self.assertIn(f"test: {patch.name} cannot go out as it is: {why}; ", run.said)
            self.assertEqual((run.calls, run.again, self.files()), ([], [], left))
        # Rehearsed with --commit it is only said. Without it the patch is made again, and that one goes out.
        run = self.release(publishing=1, commit=self.COMMIT, dry_run=1)
        self.assertIn(f"a real run stops here: {patch.name} cannot go out as it is: {why}; ", run.said)
        self.assert_listed(run, "0.1.64")
        self.assertEqual((run.calls, self.files()), ([], left))
        run = self.release(publishing=1, dry_run=1)
        self.assertEqual((run.made, run.again), ([f"{MAC} 0.1.65"], [("0.1.65", why)]))
        left = self.files()
        run = self.release(publishing=1, commit=self.COMMIT)
        self.assert_listed(run, *self.SOURCES)
        self.assertEqual((run.calls, self.files()), ([], left))

    def test_publishing_makes_the_patches_of_its_own_build_and_those_that_are_not_there(self):
        self.build("x")
        run = self.release(publishing=1, commit=self.COMMIT, reuse=0)
        self.assertEqual(run.again, [(source, "0.1.67 was built again since") for source in self.SOURCES])
        self.assert_listed(run, *self.SOURCES)
        for name in self.both("0.1.64"):
            (self.out / name).unlink()
        run = self.release(publishing=1, commit=self.COMMIT)
        self.assertEqual((run.made, run.again), ([f"{MAC} 0.1.64"], []))
        self.assert_listed(run, *self.SOURCES)

    # ---- kept for the next run, or removed ----

    def test_patches_wait_for_the_next_run_when_github_does_not_say_what_is_published(self):
        for publishing, dry_run, said in ((0, 0, "note: could not list the releases"),
                                          (1, 1, "a real run stops here: could not list the releases"),
                                          (1, 0, "test: could not list the releases")):
            run = self.release(script="github() { return 1; }", publishing=publishing, dry_run=dry_run)
            self.assertIn(said, run.said)
            if publishing and not dry_run:
                self.assertEqual(run.code, 1)
            else:
                self.assert_listed(run)
            self.assertEqual(self.changed(), set())
        run = self.release()
        self.assert_listed(run, *self.SOURCES)
        self.assertEqual((run.calls, self.changed()), ([], set()))

    def test_a_patch_waits_for_the_next_run_when_the_pointer_of_its_release_cannot_be_read(self):
        stale = [self.patch("0.1.63", platform) for platform in helper.PLATFORMS]
        for patch in stale:
            patch.write_text("from an earlier run")
        pointer = self.pointer("0.1.64").read_bytes()
        self.pointer("0.1.64").unlink()
        run = self.release(MAC, WINDOWS)
        self.assertIn(f"note: the {MAC} pointer of v0.1.64 does not check out", run.said)
        self.assert_listed(run, "0.1.65")
        self.assert_listed(run, *self.SOURCES, platform=WINDOWS)
        # Nothing of macOS' goes; Windows' part of the run was a good one.
        self.assertEqual([patch.exists() for patch in stale], [True, False])
        self.assertEqual(self.changed(), {stale[0].name})
        self.pointer("0.1.64").write_bytes(pointer)
        again = self.release()
        self.assert_listed(again, *self.SOURCES)
        self.assertEqual((run.calls, again.calls, self.changed()), ([], [], set()))

    def test_a_good_run_removes_the_patches_it_no_longer_lists_and_nothing_else(self):
        # 0.1.66 comes out and 0.1.64 is taken back.
        self.publish("0.1.66")
        shutil.rmtree(self.site / "v0.1.64")
        others = ["SHA256SUMS", "Claude-Manager-0.1.67-notes.json", helper.patch_file("0.1.6", MAC, "0.1.5")]
        for name in others:
            (self.out / name).write_text(name)
        self.record("0.1.63").write_text("a record without its patch")
        run = self.release()
        self.assert_listed(run, "0.1.66", "0.1.65")
        self.assertEqual(run.made, [f"{MAC} 0.1.66"])
        self.assertEqual(self.changed(), {*others, *self.both("0.1.66"), *self.both("0.1.64")})
        self.assertFalse(self.both("0.1.64") & set(self.files()))
        # A platform that gets no patches keeps none: macOS with no first version, Windows' empty stand-in.
        run = self.release(script="CM_RELEASE_PATCH_SINCE=-")
        self.assertEqual((run.code, run.lists), (0, {}), run.said)
        self.assertEqual(set(self.files()), {*others, *(name for name in self.before if f"-{MAC}-from-" not in name)})
        run = self.release(WINDOWS, dry_run=1, fake=1)
        self.assertEqual((run.code, run.lists), (0, {}), run.said)
        artifacts = {helper.artifact_name(VERSION, platform) for platform in helper.PLATFORMS}
        self.assertEqual(set(self.files()), {*others, *artifacts})

    # ---- no patch ----

    def test_a_run_that_fails_while_making_a_patch_leaves_none_that_looks_checked(self):
        self.publish("0.1.65", "x")
        patch = self.patch("0.1.65").name
        for failure, left in (('make_patch() { die "no patch"; }', set()),
                              ('make_patch() { echo half >"$5"; exit 1; }', {patch}),
                              ('eval "real_$(declare -f py)"\n'
                               'py() { [[ $1 != file-facts || $2 != *-from-* ]] && real_py "$@"; }', {patch}),
                              ("sign_document() { return 1; }", {patch})):
            self.put_back("0.1.65")
            run = self.release(script=failure)
            self.assertEqual(run.code, 1, failure)
            self.assertEqual(self.both("0.1.65") & set(self.files()), left, failure)
            self.assertNotEqual(self.files().get(patch), self.before[patch], failure)
        run = self.release()
        self.assertEqual(run.again, [("0.1.65", "nothing says it was checked")])
        self.assert_listed(run, *self.SOURCES)

    def test_a_release_that_cannot_be_downloaded_stops_publishing_and_leaves_no_old_patch(self):
        self.publish("0.1.65", "x")
        self.published("0.1.65").unlink()
        for publishing in (0, 1):
            self.put_back("0.1.65")
            run = self.release(publishing=publishing)
            self.assertIn("could not download", run.said)
            self.assertEqual((run.made, self.changed()), ([], self.both("0.1.65")))
            self.assertFalse(self.both("0.1.65") & set(self.files()))
            if publishing:
                self.assertEqual(run.code, 1)
            else:
                self.assert_listed(run, "0.1.64")

    def test_a_patch_no_smaller_than_the_release_is_left_out(self):
        self.build("x")
        # The one from 0.1.65 is a byte larger, the one from 0.1.64 the same size.
        run = self.release(script='make_patch() { cp "$4" "$5"; [[ $2 != 0.1.65 ]] || echo >>"$5"; }')
        for source in self.SOURCES:
            self.assertIn(f"the patch from {source} is no smaller than the whole release", run.said)
            self.assertFalse(self.both(source) & set(self.files()))
        self.assert_listed(run)
        self.assert_listed(self.release(script='make_patch() { head -c 999 "$4" >"$5"; }'), *self.SOURCES)

    def test_a_release_whose_app_refuses_the_new_one_gets_no_patch(self):
        self.publish("0.1.64", "x")
        run = self.release(script='make_patch() { say "the app of $2 would refuse it"; rm -f "$5"; }')
        self.assertIn("the app of 0.1.64 would refuse it", run.said)
        self.assert_listed(run, "0.1.65")
        self.assertFalse(self.both("0.1.64") & set(self.files()))

    def test_a_new_record_that_does_not_check_out_stops_the_run(self):
        self.build("x")
        for script, key, why in (
                # Signed with a key nobody trusts, with another one than it names, and right but its patch changed.
                (f"open_release_key() {{ signing_id={self.stranger.id}; }}", self.stranger, self.UNSIGNED),
                (f"open_release_key() {{ signing_id={self.key.id}; }}", self.stranger, self.UNSIGNED),
                ('eval "real_$(declare -f sign_document)"\n'
                 'sign_document() { real_sign_document "$@"; echo >>"${2%.checked.json}"; }', self.key, self.CHANGED)):
            run = self.release(script=script, key=key)
            self.assertEqual(run.code, 1, run.said)
            self.assertIn(f"test: the record of {self.patch('0.1.65').name} does not check out: {why}\n", run.said)
            self.assertEqual((run.made, run.lists), ([f"{MAC} 0.1.65"], {f"patches-{MAC}.txt": ""}))


if __name__ == "__main__":
    unittest.main()
