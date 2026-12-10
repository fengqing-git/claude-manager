"""Who may write to GitHub (scripts/release/lib.sh github_identities), with a stand-in gh."""

from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

PRELUDE = """
set -euo pipefail
root=$1 tmp=$2 dry_run=$3
prog=test
source "$root/scripts/release/lib.sh"
"""

# Answers `gh api user --jq .login` with $FAKE_LOGIN (failing when it is empty, as gh does when
# signed out) and records every other call.
FAKE_GH = """#!/bin/bash
if [[ $1 == api && $2 == user ]]; then
    [[ -n ${FAKE_LOGIN:-} ]] || { echo "not signed in" >&2; exit 4; }
    printf '%s\\n' "$FAKE_LOGIN"
    exit 0
fi
printf '%s\\n' "$*" >>"$FAKE_GH_LOG"
"""


class GitHubIdentity(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.folder)])
        bin_folder = self.folder / "bin"
        bin_folder.mkdir()
        (bin_folder / "gh").write_text(FAKE_GH)
        (bin_folder / "gh").chmod(0o755)
        self.log = self.folder / "gh.log"
        self.path = f"{bin_folder}:/usr/bin:/bin"

    def write(self, login, dry_run=0):
        """github_write as gh's signed-in <login>; returns the result and the writes gh saw."""
        self.log.unlink(missing_ok=True)
        environment = {"PATH": self.path, "FAKE_LOGIN": login, "FAKE_GH_LOG": str(self.log), "HOME": str(self.folder)}
        result = subprocess.run(
            ["bash", "-c", PRELUDE + 'github_write release edit v9.9.9 --draft=false; echo after',
             "test", str(ROOT), str(self.folder), str(dry_run)],
            capture_output=True, text=True, env=environment)
        writes = self.log.read_text().splitlines() if self.log.exists() else []
        return result, writes

    def test_each_listed_account_may_write(self):
        for login in ("zoefix", "fengqing-git"):
            result, writes = self.write(login)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(writes, ["release edit v9.9.9 --draft=false"], login)

    def test_any_other_account_stops_before_writing(self):
        for login in ("someone-else", "zoefix2", "fengqing", "zoefix fengqing-git", "*", ""):
            result, writes = self.write(login)
            self.assertEqual(result.returncode, 1, login)
            self.assertEqual(writes, [], login)
            self.assertNotIn("after", result.stdout, login)
            self.assertIn("may not write releases (zoefix fengqing-git may)", result.stderr, login)
            self.assertIn(f"signed in as {login or 'no one'}", result.stderr, login)

    def test_a_dry_run_only_prints_and_reports_the_account(self):
        result, writes = self.write("someone-else", dry_run=1)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(writes, [])
        self.assertIn("would run: gh release edit v9.9.9 --draft=false", result.stderr)
        checked = subprocess.run(
            ["bash", "-c", PRELUDE + "check_identity; echo after", "test", str(ROOT), str(self.folder), "1"],
            capture_output=True, text=True,
            env={"PATH": self.path, "FAKE_LOGIN": "someone-else", "FAKE_GH_LOG": str(self.log),
                 "HOME": str(self.folder)})
        self.assertEqual(checked.returncode, 0, checked.stderr)
        self.assertIn("a real run stops here: gh is signed in as someone-else", checked.stderr)
        self.assertEqual(checked.stdout.strip(), "after")

    def test_the_list_is_kept_in_one_place_and_no_script_changes_gh_accounts(self):
        scripts = [ROOT / "release.sh", *sorted((ROOT / "scripts/release").glob("*.sh"))]
        lists = [path for path in scripts if re.search(r"^github_identities=", path.read_text(), re.M)]
        self.assertEqual(lists, [ROOT / "scripts/release/lib.sh"])
        for path in scripts:
            text = path.read_text()
            self.assertNotRegex(text, r'==\s*"?zoefix"?(\s|\]|$)', path.name)
            for line in text.splitlines():
                if not line.lstrip().startswith("#"):
                    self.assertNotRegex(line, r"\bgh\s+auth\s+(switch|login|logout)\b", path.name)


if __name__ == "__main__":
    unittest.main()
