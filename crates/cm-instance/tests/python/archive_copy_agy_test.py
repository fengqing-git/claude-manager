"""What of Google's agy a copy of an account takes along."""

import hashlib
import importlib.util
import os
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest import mock


SCRIPT = Path(__file__).resolve().parents[2] / "assets/cm-archive-copy.py"
SPEC = importlib.util.spec_from_file_location("archive_copy", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)

USER = "/Users/example"
GEMINI = "Users/example/.gemini"
CLI = GEMINI + "/antigravity-cli"
ID = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"
# Words that are in no file of a copy.
SIGN_IN, KEY, NUMBER = b"made-up-sign-in", b"made-up-key", b"11111111-2222-4333-8444-555555555555"
WORDS = b"made-up-words"
# Of the person's at Google, which agy notes once somebody signed in with an account.
PROJECT = b"made-up-project-0000"
SECRETS = (SIGN_IN, KEY, NUMBER, WORDS, PROJECT)
TOKEN = b'{"token": {"access_token": "' + SIGN_IN + b'"}}'
NOTE = b"# Written by Claude Manager at every start; changes are overwritten.\n"

# What the person wrote.
THEIRS = {
    "GEMINI.md": "一句话就好。\n".encode(), "AGENTS.md": b"Answer in one line.\n",
    "settings.json": b'{"theme": "mine"}\n', "commands/mine.toml": b'prompt = "Look at {{args}}."\n',
    "skills/mine/SKILL.md": b"---\nname: mine\n---\n",
    "config/GEMINI.md": b"mine\n", "config/AGENTS.md": b"mine\n", "config/hooks.json": b"{}\n",
    "config/rules/mine.md": b"mine\n", "config/skills/more/SKILL.md": b"mine\n",
    "config/skills/more/scripts/run.sh": b"#!/bin/sh\n", "config/agents/reviewer.md": b"mine\n",
    **{"config/" + name + ".json": b"{}\n" for name in ("skills", "rules", "agents", "plugins")},
    "antigravity-cli/themes/mine.yaml": b"mine\n", "antigravity-cli/statusline.sh": b"#!/bin/sh\n",
    "antigravity-cli/settings.json": b'{"modelProvider": "gemini", "colorScheme": "mine"}\n',
    "antigravity-cli/keybindings.json": b"{}\n", "antigravity-cli/skills/own/SKILL.md": b"mine\n",
}
# What agy 1.6.6 left there after some conversations, and its sign-in under the names it looks for
# and under others, for nobody promised where that is.
GOOGLES = {
    **{"antigravity-cli/" + name: TOKEN for name in (
        "antigravity-oauth-token", "antigravity-oauth-token-unified", "antigravity-oauth-token-unified-session",
        "credentials.json", "sign_in_of_a_later_version", "auth/session.bin", "settings.json.corrupted.1",
        ".settings.json.cm-a1b2c3")},
    **{name: TOKEN for name in (
        "oauth_creds.json", "google_accounts.json", "antigravity-oauth-token", "credentials/one.db",
        "antigravity/mcp_oauth_tokens.json", "config/config.json", "config/mcp_config.json",
        "config/antigravity-oauth-token", "config/projects/one.json", "config/plugins/one/data", "tmp/one",
        "surprise", "settings.json.orig", "GEMINI.md.lock/token")},
    **{"antigravity-cli/" + name: WORDS for name in (
        "history.jsonl", "conversations/" + ID + ".db", "conversations/" + ID + ".db-wal", "conversations_precompact/" + ID + ".db",
        "conversation_summaries.db", "conversation_summaries.db-wal", "brain/" + ID + "/plan.md",
        "brain/" + ID + "/.system_generated/logs/transcript.jsonl", "annotations/" + ID + ".pbtxt",
        "implicit/" + ID + ".pb", "media_cas/one", "log/acp-server-1.log", "cli.log", "worktrees/one/main.rs",
        "cache/last_conversations.json", "crashes/one", "mcp/notes/echo.json", "builtin/keep.txt")},
    "antigravity-cli/installation_id": NUMBER, "antigravity-cli/jetski_state.pbtxt": NUMBER,
    "antigravity-cli/cache/default_project_id.txt": PROJECT,
    "config/projects/default-cli-project.json": b'{"project": "' + PROJECT + b'"}',
}
# What Claude Manager put into Linux for it.
OURS = {
    "usr/local/lib/cm/agy/1.6.6/agy": b"program", "usr/local/lib/cm/agy/.download/cadbc20a9404/piece-0001": b"half",
    "usr/local/bin/agy": b"#!/bin/sh\n" + NOTE, "usr/local/bin/.agy.cm-a1B2c3": b"half",
    "usr/local/libexec/cm/agy": b"#!/bin/sh\n" + NOTE, "usr/local/libexec/cm/agy-settings": NOTE,
    "usr/local/libexec/cm/.agy-settings.cm-a1B2c3": b"half", "usr/local/libexec/cm/.agy.cm-a1B2c3": b"half",
    "usr/local/libexec/cm/agy-mcp": NOTE, "usr/local/libexec/cm/agy-guard.py": NOTE,
    "Users/example/.cache/cm/agy/0b7c/lock": b"1", "Users/example/.cache/cm/agy-modes/0b7c": b"plan",
    "var/lib/cm/agy/key": b"key=" + KEY + b"\nend\n", "var/lib/cm/agy/.key.cm-a1B2c3": b"key=" + KEY,
}


class AgyCopyTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name) / "root"
        self.root.mkdir()

    def write(self, files, below=""):
        for name, contents in files.items():
            path = self.root / below / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(contents)

    def link(self, name, target):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.symlink_to(target)

    def copied(self, agy_is_theirs=False):
        """Every file of the copy by its name, read from the copy itself."""
        folder = Path(tempfile.mkdtemp(dir=self.root.parent))
        listing, target = folder / "entries", folder / "target"
        MODULE.file_list(self.root, listing, USER, agy_is_theirs)
        for name in MODULE.listed_paths(listing):
            original, copy = self.root / name, target / name
            if original.is_symlink():
                copy.symlink_to(os.readlink(original))
            elif original.is_dir():
                copy.mkdir()
            else:
                shutil.copy(original, copy)
        self.target = target
        return {name: (target / name).read_bytes() for name, info in MODULE.entries(target)
                if (target / name).is_file() and not (target / name).is_symlink()}

    def leaks(self, copied):
        return sorted(name for name, contents in copied.items() if any(secret in contents for secret in SECRETS))

    def whole(self):
        places = [GEMINI, "root/.gemini", "Users/other/.gemini", "home/zoe/.gemini"]
        for place in places:
            self.write(THEIRS, place)
            self.write(GOOGLES, place)
        others = {"Users/example/notes.txt": b"mine", "var/lib/cm/provisioned": b"", "usr/local/libexec/cm/session": b""}
        self.write(others)
        self.write(OURS)
        self.link("usr/local/lib/cm/agy/current", "1.6.6")
        return {**others, **{place + "/" + name: held for name, held in THEIRS.items() for place in places}}

    def test_only_what_the_person_wrote_goes_along(self):
        expected = self.whole()
        copied = self.copied()
        self.assertEqual([], self.leaks(copied))
        self.assertEqual(expected, copied)
        for gone in ("usr/local/lib/cm/agy", "var/lib/cm/agy"):
            self.assertFalse((self.target / gone).exists())

    def test_it_is_the_list_that_keeps_the_sign_ins_here(self):
        """Without each of its parts this would see them: it is not blind."""
        self.whole()
        with mock.patch.object(MODULE, "is_gemini_setting", lambda name, info: True):
            leaks = self.leaks(self.copied())
        for name in ("sign_in_of_a_later_version", "auth/session.bin"):
            self.assertIn(CLI + "/" + name, leaks)
        self.assertIn(GEMINI + "/oauth_creds.json", leaks)
        with mock.patch.object(MODULE, "AGY_KEY", "nowhere"):
            self.assertIn("var/lib/cm/agy/key", self.leaks(self.copied()))

    def test_a_projects_own_folder_goes_along_whole(self):
        project = {"Users/example/app/.gemini/" + name: b"theirs" for name in
                   ("settings.json", "oauth_creds.json", "config/config.json", "brain/one")}
        self.write(project)
        self.assertEqual(project, self.copied())

    def test_another_folder_agy_was_told_to_use_keeps_its_sign_in_and_conversations(self):
        self.write({name.removeprefix("antigravity-cli/"): held for name, held in GOOGLES.items()
                    if name.startswith("antigravity-cli/")}, "Users/example/agy-work")
        self.write({"notes.txt": b"mine"}, "Users/example/agy-work")
        copied = self.copied()
        self.assertIn("Users/example/agy-work/notes.txt", copied)
        for name in copied:
            for private in ("antigravity-oauth-token", "conversation", "brain", "history", "log/", "installation_id"):
                self.assertNotIn("agy-work/" + private, name)

    def test_a_sign_in_saved_elsewhere_stays_too(self):
        self.write({"srv/backup/antigravity-oauth-token": TOKEN, "srv/backup/antigravity-oauth-token.old": TOKEN,
                    "srv/backup/brain.txt": b"mine", "srv/other/brain/one": b"mine"})
        self.assertEqual({"srv/backup/brain.txt": b"mine", "srv/other/brain/one": b"mine"}, self.copied())

    def test_links_and_second_names_take_nothing_out(self):
        self.write({"antigravity-oauth-token": TOKEN, "brain/one/plan.md": WORDS, "settings.json": b"{}"}, CLI)
        self.write({"Users/example/keys/agy": TOKEN, "Users/example/talks/" + ID + ".db": WORDS,
                    "Users/example/dotfiles/GEMINI.md": b"mine"})
        self.link(CLI + "/antigravity-oauth-token-unified", "../../keys/agy")
        self.link(CLI + "/conversations", USER + "/talks")
        self.link(CLI + "/installation_id", "../gone")
        self.link(GEMINI + "/GEMINI.md", "../dotfiles/GEMINI.md")
        self.link(GEMINI + "/skills", "antigravity-cli")
        self.link(CLI + "/skills/one", "../antigravity-oauth-token")
        for name in ("Users/example/also.txt", GEMINI + "/AGENTS.md"):
            os.link(self.root / CLI / "antigravity-oauth-token", self.root / name)
        self.write({"var/lib/cm/agy/key": b"key=" + KEY})
        os.link(self.root / "var/lib/cm/agy/key", self.root / "Users/example/kept.txt")
        self.assertEqual({CLI + "/settings.json": b"{}", "Users/example/dotfiles/GEMINI.md": b"mine"}, self.copied())
        self.assertEqual([], [name for name, _ in MODULE.entries(self.target) if (self.target / name).is_symlink()])

    def test_folders_that_are_links_have_the_same_list(self):
        whole = {"Users/example/dotfiles/gemini": THEIRS | GOOGLES}
        parts = {part: {name.removeprefix(part + "/"): held for name, held in (THEIRS | GOOGLES).items()
                        if name.startswith(part + "/")} for part in ("config", "antigravity-cli")}
        for place, files in whole.items():
            self.write(files, place)
        self.link(GEMINI, "dotfiles/gemini")
        for part, files in parts.items():
            self.write(files, "srv/zoe/" + part)
            self.link("home/zoe/.gemini/" + part, "/srv/zoe/" + part)
        copied = self.copied()
        self.assertEqual([], self.leaks(copied))
        self.assertEqual({**{"Users/example/dotfiles/gemini/" + name: held for name, held in THEIRS.items()},
                          **{"srv/zoe/" + name: held for name, held in THEIRS.items()
                             if name.startswith(("config/", "antigravity-cli/"))}}, copied)
        self.assertTrue((self.target / "home/zoe/.gemini/config").is_symlink())

    def test_a_link_that_would_leave_everything_behind_is_refused(self):
        self.link(CLI, USER)
        with self.assertRaises(MODULE.Refused) as refused:
            self.copied()
        self.assertEqual("unsafe_session_alias", str(refused.exception))

    def test_an_agy_that_somebody_else_put_there_stays_theirs(self):
        theirs = {"usr/local/bin/agy": b"#!/bin/sh\nexec mine\n", "Users/example/.local/bin/agy": b"theirs"}
        self.write(theirs)
        self.assertEqual(theirs, self.copied())

    def test_worktrees_with_files_in_them_are_counted(self):
        self.assertEqual(0, MODULE.agy_worktrees(self.root, USER))
        trees = CLI + "/worktrees/" + ID
        for name in ("/subagent-Helper-self-f05c8462/main.rs", "/subagent-Helper-self-f05c8462/.git",
                     "/subagent-Tester-self-40581673/deep/er/file"):
            self.write({trees + name: b"mine"})
        (self.root / trees / "subagent-Gone-self-00000000/src").mkdir(parents=True)
        self.write({CLI + "/worktrees/loose": b""})
        self.link(CLI + "/worktrees/elsewhere", "/")
        self.assertEqual(2, MODULE.agy_worktrees(self.root, USER), "two of one conversation")
        self.write({"root/.gemini/antigravity-cli/worktrees/" + ID + "/subagent-One-self-1/main.rs": b"mine"})
        self.assertEqual(3, MODULE.agy_worktrees(self.root, USER))
        self.assertEqual(0, MODULE.codex_worktrees(self.root, USER), "none of them is Codex's")
        self.assertEqual({}, self.copied())

    def test_worktrees_kept_elsewhere_go_along_and_are_not_counted(self):
        kept = {"Users/example/trees/" + ID + "/subagent-One-self-1/main.rs": b"mine"}
        self.write(kept)
        (self.root / CLI).mkdir(parents=True)
        self.link(CLI + "/worktrees", "../../trees")
        self.assertEqual(0, MODULE.agy_worktrees(self.root, USER))
        self.assertEqual(kept, self.copied())

    def test_a_sign_in_in_a_keyring_stops_the_copy(self):
        ring = "Users/example/.local/share/keyrings/login.keyring"
        named = hashlib.md5(b"antigravity").hexdigest().encode()
        for held, stops in [(b"GnomeKeyring\n\r\0\n" + named, True),
                            (b"[1:attribute1]\nname=username\ntype=string\nvalue=antigravity\n", True),
                            (b"[1]\ndisplay-name=notes about antigravity\n", False),
                            (b"GnomeKeyring\n\r\0\n" + hashlib.md5(b"gemini-cli-oauth").hexdigest().encode(), False)]:
            with self.subTest(held=held):
                self.write({ring: held})
                self.assertEqual(stops, MODULE.agy_in_keyring(self.root, USER))
        self.assertEqual({ring: held}, self.copied())
        self.write({ring: named})
        with self.assertRaises(MODULE.Refused) as refused:
            self.copied()
        self.assertEqual("agy_sign_in_in_keyring", str(refused.exception))

    def test_a_sign_in_that_is_a_file_is_seen_without_a_look_into_it(self):
        token = "/antigravity-oauth-token"
        for place, held, is_one in [(CLI + token, b"", False), (GEMINI + "/oauth_creds.json", b"{}", False),
                                    ("Users/example/app" + token, TOKEN, False), (CLI + token + "/one", TOKEN, False),
                                    (CLI + token, TOKEN, True), (CLI + token + "-unified-session", TOKEN, True),
                                    (GEMINI + token, TOKEN, True), (GEMINI + "/config" + token, TOKEN, True),
                                    ("root/.gemini/antigravity-cli" + token, TOKEN, True)]:
            with self.subTest(place=place, held=held), mock.patch.object(MODULE, "small_file", side_effect=AssertionError):
                shutil.rmtree(self.root)
                self.write({place: held})
                self.assertEqual(is_one, MODULE.agy_signed_in_file(self.root, USER))
        self.write({"Users/example/kept/token": TOKEN})
        (self.root / "root/.gemini/antigravity-cli" / token[1:]).unlink()
        self.link("root/.gemini/antigravity-cli" + token, "/Users/example/kept/token")
        self.assertTrue(MODULE.agy_signed_in_file(self.root, USER), "where the link leads")

    def test_an_agy_that_is_none_of_ours_goes_along_whole(self):
        theirs = {
            "Users/example/.local/share/keyrings/login.keyring": hashlib.md5(b"antigravity").hexdigest().encode(),
            CLI + "/conversations/" + ID + ".db": b"what was said",
            CLI + "/history.jsonl": b"{}\n",
            CLI + "/antigravity-oauth-token": b"made-up",
            CLI + "/worktrees/" + ID + "/subagent-One-self-1/main.rs": b"mine",
            "Users/example/.gemini/oauth_creds.json": b"{}",
            "Users/example/.local/bin/agy": b"theirs",
        }
        self.write(theirs)
        self.assertEqual(theirs, self.copied(agy_is_theirs=True))

    def test_the_key_that_claude_manager_keeps_never_goes_along_whosever_the_agy_is(self):
        theirs = {"usr/local/bin/agy": b"#!/bin/sh\nexec mine\n", CLI + "/history.jsonl": b"{}\n",
                  CLI + "/antigravity-oauth-token": b"made-up", "var/lib/cm/provisioned": b""}
        keys = ["Users/example/second-name", *("var/lib/cm/agy/" + name for name in (".key.before", ".key.cm-a1B2c3", "key"))]
        self.write({**theirs, **{name: b"key=" + KEY + b"\nend\n" for name in keys[1:]}})
        os.link(self.root / keys[-1], self.root / keys[0])
        self.assertEqual(theirs, self.copied(agy_is_theirs=True))
        self.assertFalse((self.target / "var/lib/cm/agy").exists())
        self.assertEqual([], self.leaks(self.copied()))
        with mock.patch.object(MODULE, "AGY_KEY", "nowhere"):
            for agy_is_theirs in (True, False):
                self.assertEqual(keys, self.leaks(self.copied(agy_is_theirs)), "nothing else keeps it here")

    def test_where_a_link_leads_the_key_stays_too(self):
        self.write({"srv/kept/key": b"key=" + KEY, "srv/kept.txt": b"mine"})
        self.link("var/lib/cm/agy", "/srv/kept")
        for agy_is_theirs in (True, False):
            with self.subTest(agy_is_theirs=agy_is_theirs):
                self.assertEqual({"srv/kept.txt": b"mine"}, self.copied(agy_is_theirs))

    def test_what_was_put_aside_of_ours_never_goes_along(self):
        kept = {GEMINI + "/removed-antigravity-cli.txt": b"a note", GEMINI + "/removed-antigravity-cli-mine/a": b"mine"}
        self.write(kept)
        for folder in ("removed-antigravity-cli", "removed-antigravity-cli-2", "removed-antigravity-cli-13"):
            for home in (GEMINI, "root/.gemini"):
                self.write({home + "/" + folder + "/next/sign-in": TOKEN})
        os.link(self.root / GEMINI / "removed-antigravity-cli/next/sign-in", self.root / "Users/example/second-name")
        self.assertEqual(kept, self.copied(agy_is_theirs=True))
        self.assertEqual([], self.leaks(self.copied()))


if __name__ == "__main__":
    unittest.main()
