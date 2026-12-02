"""scripts/release/patches.sh, run in bash as release.sh sources it."""

from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

PRELUDE = """
set -euo pipefail
root=$1 tmp=$2 publishing=$3
prog=test dry_run=0 version=0.1.56 artifacts=$tmp/artifacts target_dir=$tmp/target
source "$root/scripts/release/lib.sh"
source "$root/scripts/release/patches.sh"
"""


def bash(script, folder, publishing=0):
    return subprocess.run(["bash", "-c", PRELUDE + script, "test", str(ROOT), str(folder), str(publishing)],
                          capture_output=True, text=True)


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

    def test_both_platforms_make_patches_from_0_1_55(self):
        result = bash('patch_since macos-arm64; patch_since windows-x64', self.folder)
        self.assertEqual(result.stdout.split(), ["0.1.55", "0.1.55"], result.stderr)


if __name__ == "__main__":
    unittest.main()
