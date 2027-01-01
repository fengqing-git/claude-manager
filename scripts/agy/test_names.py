"""Offline tests: `python3 -I -m unittest discover -s scripts/agy -p 'test_*.py'`."""

import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import names  # noqa: E402
import pin  # noqa: E402

COPIER = pin.REPO / "crates/cm-instance/assets/cm-archive-copy.py"
# Of agy's own: what says nothing of the person or the computer.
HARMLESS = {"builtin", "bin", "mcp", "updater", "daemon", "presence", ".settings.json.cm-??????"}


class Names(unittest.TestCase):
    def test_each_name_is_known_by_its_list(self):
        self.assertIn("history.jsonl*", names.lists()["records"])
        self.assertIn("themes", names.lists()["theirs"])
        written = ["settings.json", "settings.json.corrupted.1", "history.jsonl", "conversation_summaries.db-wal",
                   "antigravity-oauth-token-unified", "worktrees/one", ".settings.json.cm-a1B2c3"]
        self.assertEqual(self.strangers([f"antigravity-cli/{name}" for name in written]), [])
        self.assertEqual(self.strangers(["antigravity-cli/new.db", "antigravity-cli/Brain/x", "antigravity-cli/log/new"]),
                         ["antigravity-cli/Brain", "antigravity-cli/new.db"])

    def test_beside_its_own_folder_new_names_are_seen_too(self):
        self.assertEqual(self.strangers(["config/config.json", "config/projects/x", "removed-antigravity-cli-2/x"]), [])
        self.assertEqual(self.strangers(["oauth_creds.json", "config/new.json"]), ["config/new.json", "oauth_creds.json"])

    def test_only_what_somebody_else_put_there_is_let_by(self):
        written = ["config/hooks.json", "config/hooks/one", "antigravity-cli/hooks", "skills/one/SKILL.md"]
        self.assertEqual(self.strangers(written, put=["config/hooks.json", "skills/one/SKILL.md"]),
                         ["antigravity-cli/hooks", "config/hooks"])

    def strangers(self, files, put=()):
        with tempfile.TemporaryDirectory() as folder:
            for name in files:
                path = Path(folder, name)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("")
            return names.strangers(Path(folder), put)

    def test_a_script_written_another_way_stops_it(self):
        text = names.REMOVE.read_text(encoding="utf-8")
        for old, new in (("case ${entry##*/} in", "case $entry in"), ("    worktrees)\n", "    worktrees | *)\n        ;;\n    x)\n")):
            self.assertIn(old, text)
            with self.subTest(old), self.assertRaises(SystemExit):
                names.lists(text.replace(old, new))

    def test_a_copy_leaves_all_of_it_behind_too(self):
        """Also where agy was told to use another folder, of which only what is known stays behind."""
        spec = importlib.util.spec_from_file_location("archive_copy", COPIER)
        copier = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(copier)
        known = names.lists()
        for pattern in known["records"] + [name for name in known["agys"] if name not in HARMLESS]:
            with self.subTest(pattern):
                self.assertTrue(copier.is_agy_private(pattern.replace("*", "")))


if __name__ == "__main__":
    unittest.main()
