"""Run with python3 -B crates/cm-instance/tests/archive_copy_test.py."""

import importlib.util
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock
from types import SimpleNamespace


SCRIPT = Path(__file__).resolve().parents[1] / "assets/cm-archive-copy.py"
SPEC = importlib.util.spec_from_file_location("archive_copy", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
SID = "11111111-1111-4111-8111-111111111111"


class ArchiveCopyTests(unittest.TestCase):
    def table(self):
        return {"partitiontable": {"label": "gpt", "id": SID,
                "device": "/dev/loop2", "unit": "sectors", "firstlba": 2048,
                "lastlba": 32734, "sectorsize": 512, "partitions": [
                    {"node": "/dev/loop2p1", "start": 4096, "size": 28000,
                     "type": MODULE.LINUX, "uuid": "21111111-1111-4111-8111-111111111111",
                     "name": "root", "attrs": "GUID:60"},
                    {"node": "/dev/loop2p15", "start": 2048, "size": 2048,
                     "type": MODULE.EFI, "uuid": "31111111-1111-4111-8111-111111111111",
                     "name": "EFI System"}]}}

    def parse(self, value):
        return MODULE.partition_table(value, "/dev/loop2", 16 * 1024 * 1024)

    def test_preserves_partition_numbers_identifiers_and_attributes(self):
        result = self.parse(self.table())
        rendered = MODULE.sfdisk_input(result, "/dev/loop3").decode()
        self.assertIn("/dev/loop3p15 :", rendered)
        self.assertIn('attrs="GUID:60"', rendered)
        self.assertIn("label-id: " + SID, rendered)
        self.assertEqual([1, 15], [part["number"] for part in result["parts"]])

    def test_rejects_non_gpt_and_wrong_device(self):
        for key, value in [("label", "dos"), ("device", "/dev/sda"),
                           ("sectorsize", 4096), ("unit", "cylinders")]:
            with self.subTest(key=key):
                table = self.table()
                table["partitiontable"][key] = value
                with self.assertRaises(MODULE.Refused):
                    self.parse(table)

    def test_rejects_overlap_out_of_bounds_and_boolean_geometry(self):
        for updates in [{"start": 2048}, {"size": 40000}, {"start": True}, {"size": 0}]:
            table = self.table()
            table["partitiontable"]["partitions"][0].update(updates)
            with self.subTest(updates=updates), self.assertRaises(MODULE.Refused):
                self.parse(table)

    def test_rejects_partition_path_and_metadata_injection(self):
        for updates in [{"node": "/dev/sdap1"}, {"node": "/dev/loop2p1\n/tmp/x"},
                        {"name": "root\nsize=1"}, {"attrs": "x\nlabel: dos"},
                        {"unexpected": "extra"}, {"type": SID}]:
            table = self.table()
            table["partitiontable"]["partitions"][0].update(updates)
            with self.subTest(updates=updates), self.assertRaises(MODULE.Refused):
                self.parse(table)

    def test_rejects_duplicate_ids_and_partition_numbers(self):
        table = self.table()
        table["partitiontable"]["partitions"][1]["uuid"] = table["partitiontable"]["partitions"][0]["uuid"]
        with self.assertRaises(MODULE.Refused):
            self.parse(table)
        table = self.table()
        table["partitiontable"]["partitions"][1]["node"] = "/dev/loop2p1"
        with self.assertRaises(MODULE.Refused):
            self.parse(table)

    def test_only_supported_single_root_and_efi_layout(self):
        table = self.table()
        table["partitiontable"]["partitions"].pop()
        with self.assertRaises(MODULE.Refused):
            self.parse(table)

    def test_discoverable_arm64_and_x86_root_identifiers_are_preserved(self):
        for kind in MODULE.ROOT_TYPES:
            table = self.table()
            table["partitiontable"]["partitions"][0]["type"] = kind
            self.assertEqual(kind, self.parse(table)["parts"][0]["type"])

    def test_home_parameters_are_bounded_and_exact(self):
        self.assertEqual(("/Users/example", False, False), MODULE.parameters(b'{"home":"/Users/example"}'))
        self.assertEqual(("/Users/example", True, False),
                         MODULE.parameters(b'{"home":"/Users/example","identify":true}'))
        self.assertEqual(("/Users/example", False, True),
                         MODULE.parameters(b'{"home":"/Users/example","agyIsTheirs":true}'))
        self.assertEqual(("/Users/example", True, True),
                         MODULE.parameters(b'{"home":"/Users/example","identify":true,"agyIsTheirs":true}'))
        for value in [{"home": "/"}, {"home": "/Users/../root"}, {"home": "relative"},
                      {"home": "/Users/name", "identify": False},
                      {"home": "/Users/name", "agyIsTheirs": False},
                      {"home": "/Users/name/"}, {"home": "/Users/name\n"},
                      {"home": "/Users/name", "source": "/dev/sda"}, []]:
            with self.subTest(value=value), self.assertRaises(MODULE.Refused):
                MODULE.parameters(json.dumps(value).encode())
        with self.assertRaises(MODULE.Refused):
            MODULE.parameters(b" " * 8193)

    def ext4(self, features="has_journal extent filetype metadata_csum"):
        return ("Filesystem state: clean\nFilesystem features: " + features +
                "\nBlock size: 4096\nBlock count: 1024\nInode size: 256\n"
                "Inode count: 128\nReserved block count: 10\nDefault mount options: user_xattr acl\n").encode()

    def test_ext4_requires_clean_supported_geometry_and_features(self):
        result = MODULE.ext4_settings(self.ext4(), 4 * 1024 * 1024)
        self.assertEqual(4096, result["blockSize"])
        for raw in [self.ext4("extent filetype inline_data"), self.ext4("extent filetype encrypt"),
                    self.ext4().replace(b"clean", b"not clean"),
                    self.ext4().replace(b"1024", b"1025"),
                    self.ext4().replace(b"user_xattr acl", b"journal_data")]:
            with self.subTest(raw=raw), self.assertRaises(MODULE.Refused):
                MODULE.ext4_settings(raw, 4 * 1024 * 1024)

    def fixture(self, root, relative, contents=b"retained"):
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents)
        return path

    def list_names(self, root, home="/Users/example"):
        listing = root.parent / "entries"
        counts = MODULE.file_list(root, listing, home)
        return set(MODULE.listed_paths(listing)), counts

    def test_excludes_managed_root_and_discovered_homes(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            for home in ["Users/example", "root", "home/other"]:
                for excluded in MODULE.SESSION_PATHS:
                    self.fixture(root, home + "/.claude/" + excluded +
                                 ("" if excluded.endswith(".jsonl") else "/data"), b"private")
                self.fixture(root, home + "/.claude/.credentials.json")
                self.fixture(root, home + "/.claude/settings.json")
            names, counts = self.list_names(root)
            self.assertGreater(counts[1], 20)
            self.assertTrue(all(not any("/.claude/" + item in name for item in MODULE.SESSION_PATHS)
                                for name in names))
            self.assertIn("./root/.claude/.credentials.json", names)
            self.assertIn("./Users/example/.claude/settings.json", names)

    def test_the_second_place_keeps_its_sign_in_and_no_conversations(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            home = "Users/example"
            self.fixture(root, home + "/.claude/projects/-work/" + SID + ".jsonl", b"private")
            second = root / home / ".claude-desktop"
            self.fixture(root, home + "/.claude-desktop/.credentials.json")
            self.fixture(root, home + "/.claude-desktop/.claude.json")
            self.fixture(root, home + "/.claude-desktop/skills/synced/SKILL.md")
            (second / "projects").symlink_to("/" + home + "/.claude/projects")
            # Claude Code's own history was never written.
            (second / "history.jsonl").symlink_to("/" + home + "/.claude/history.jsonl")
            self.fixture(root, home + "/.claude-desktop/tasks/kept", b"private")
            self.fixture(root, home + "/.claude-desktop/projects.kept-0a1b2c3d/-work/" + SID + ".jsonl")
            names, _ = self.list_names(root)
            for kept in (".credentials.json", ".claude.json", "skills/synced/SKILL.md"):
                self.assertIn("./" + home + "/.claude-desktop/" + kept, names)
            for left in ("projects", "projects.kept-0a1b2c3d", "history.jsonl", "tasks/kept"):
                self.assertNotIn("./" + home + "/.claude-desktop/" + left, names)
            self.assertFalse(any(SID in name for name in names))

    def test_identifies_the_second_places_account_too(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            record = json.dumps({"oauthAccount": {"emailAddress": "desk@example.com"}}).encode()
            self.fixture(root, "Users/example/.claude-desktop/.claude.json", record)
            self.assertEqual({}, MODULE.claude_account(root, "/Users/example"))
            self.assertEqual({"emailAddress": "desk@example.com"}, MODULE.claude_account(
                root, "/Users/example", (MODULE.SECOND_PLACE,)))

    def test_discovers_custom_config_path_from_native_transcripts(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            record = {"type": "user", "sessionId": SID, "message": {"role": "user", "content": "private"}}
            self.fixture(root, "var/custom/config/projects/-work/" + SID + ".jsonl",
                         json.dumps(record).encode() + b"\n")
            self.fixture(root, "var/custom/config/debug/output", b"private")
            self.fixture(root, "var/custom/config/.credentials.json")
            names, _ = self.list_names(root)
            self.assertNotIn("./var/custom/config/projects/-work/" + SID + ".jsonl", names)
            self.assertNotIn("./var/custom/config/debug/output", names)
            self.assertIn("./var/custom/config/.credentials.json", names)

    def test_unrelated_uuid_jsonl_files_do_not_remove_application_data(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            name = "opt/application/projects/work/" + SID + ".jsonl"
            self.fixture(root, name, b'{"application":"unrelated","value":42}\n')
            self.fixture(root, "opt/application/tasks/data", b"keep application tasks")
            names, _ = self.list_names(root)
            self.assertIn("./" + name, names)
            self.assertIn("./opt/application/tasks/data", names)

    def test_ambiguous_large_transcripts_refuse_export_instead_of_guessing(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            self.fixture(root, "opt/config/projects/work/" + SID + ".jsonl", b"{}\n" * 129)
            with self.assertRaisesRegex(MODULE.Refused, "unclassified_transcript"):
                self.list_names(root)

    def test_discovers_custom_config_from_native_prompt_history(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            record = {"sessionId": SID, "display": "private", "project": "/work", "timestamp": 1}
            self.fixture(root, "opt/custom/history.jsonl", json.dumps(record).encode() + b"\n")
            self.fixture(root, "opt/custom/tasks/task", b"private")
            self.fixture(root, "opt/custom/settings.json")
            self.fixture(root, "opt/other/history.jsonl", b'{"application":"unrelated"}\n')
            names, _ = self.list_names(root)
            self.assertNotIn("./opt/custom/history.jsonl", names)
            self.assertNotIn("./opt/custom/tasks/task", names)
            self.assertIn("./opt/custom/settings.json", names)
            self.assertIn("./opt/other/history.jsonl", names)

    def test_resolves_absolute_config_alias_inside_guest_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            self.fixture(root, "var/config/projects/-work/" + SID + ".jsonl", b"private")
            self.fixture(root, "var/config/.credentials.json")
            (root / "Users/example").mkdir(parents=True)
            (root / "Users/example/.claude").symlink_to("/var/config")
            names, _ = self.list_names(root)
            self.assertIn("./Users/example/.claude", names)
            self.assertNotIn("./var/config/projects/-work/" + SID + ".jsonl", names)
            self.assertIn("./var/config/.credentials.json", names)

    def test_excludes_session_directory_alias_and_hardlink_copies(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            secret = self.fixture(root, "var/sessions/-work/" + SID + ".jsonl", b"private")
            self.fixture(root, "Users/example/.claude/.credentials.json")
            (root / "Users/example/.claude/projects").symlink_to("../../../var/sessions")
            (root / "backup").mkdir()
            os.link(secret, root / "backup/alias")
            names, _ = self.list_names(root)
            self.assertNotIn("./backup/alias", names)
            self.assertNotIn("./var/sessions/-work/" + SID + ".jsonl", names)
            self.assertNotIn("./Users/example/.claude/projects", names)

    def test_rejects_escaping_cyclic_or_root_session_alias(self):
        for target in ["/", "../../../..", "projects", "/boot/efi/external"]:
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary) / "root"
                path = root / "Users/example/.claude"
                path.mkdir(parents=True)
                (path / "projects").symlink_to(target)
                with self.subTest(target=target), self.assertRaises(MODULE.Refused):
                    self.list_names(root)

    def test_rejects_session_alias_over_general_system_data(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            (root / "var").mkdir(parents=True)
            config = root / "Users/example/.claude"
            config.mkdir(parents=True)
            (config / "projects").symlink_to("/var")
            with self.assertRaisesRegex(MODULE.Refused, "unsafe_session_alias"):
                self.list_names(root)

    def test_null_file_list_preserves_whitespace_and_option_like_names(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            for name in ["--checkpoint-action=exec=bad", "line\nbreak", "space name", "tab\there"]:
                self.fixture(root, name)
            names, _ = self.list_names(root)
            self.assertIn("./--checkpoint-action=exec=bad", names)
            self.assertIn("./line\nbreak", names)

    def test_recovery_contents_are_not_silently_exported(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "root"
            self.fixture(root, "lost+found/recovered", b"unknown")
            with self.assertRaisesRegex(MODULE.Refused, "unclassified_recovery_data"):
                self.list_names(root)

    def test_verify_catches_content_metadata_and_hardlink_damage(self):
        with tempfile.TemporaryDirectory() as temporary:
            base = Path(temporary)
            source, target = base / "source", base / "target"
            original = self.fixture(source, "data")
            os.link(original, source / "alias")
            target.mkdir()
            self.fixture(target, "data")
            os.link(target / "data", target / "alias")
            for relative in ["data", "alias", "."]:
                info = (source / relative).stat()
                os.utime(target / relative, ns=(info.st_atime_ns, info.st_mtime_ns))
            listing = base / "listing"
            listing.write_bytes(b".\0./data\0./alias\0")
            with mock.patch.object(os, "listxattr", return_value=[], create=True):
                MODULE.verify_tree(source, target, listing, "ext4")
            (target / "alias").unlink()
            self.fixture(target, "alias")
            info = (source / "alias").stat()
            os.utime(target / "alias", ns=(info.st_atime_ns, info.st_mtime_ns))
            info = source.stat()
            os.utime(target, ns=(info.st_atime_ns, info.st_mtime_ns))
            with mock.patch.object(os, "listxattr", return_value=[], create=True), \
                    self.assertRaisesRegex(MODULE.Refused, "copied_hardlinks_changed"):
                MODULE.verify_tree(source, target, listing, "ext4")

    def invoke_main(self, output, result=None, error=None, identify=False):
        request = {"home": "/Users/example"}
        if identify:
            request["identify"] = True
        stdin = SimpleNamespace(buffer=io.BytesIO(json.dumps(request).encode()))
        stdout = io.StringIO()
        with mock.patch.object(MODULE, "DESTINATION", output / "disk.img"), \
                mock.patch.object(MODULE, "identify" if identify else "run",
                                  return_value=result, side_effect=error), \
                mock.patch.object(MODULE.sys, "stdin", stdin), \
                mock.patch.object(MODULE.sys, "stdout", stdout):
            status = MODULE.main()
        return status, json.loads(stdout.getvalue())

    def test_private_sidecar_matches_bounded_success_report(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            proof = {"schema": 1, "complete": True, "sourceReadOnly": True, "filesCopied": 1}
            status, output = self.invoke_main(root, result=proof)
            self.assertEqual(0, status)
            self.assertEqual(proof, output)
            self.assertEqual(output, json.loads((root / "report.json").read_text()))
            self.assertEqual(0o600, (root / "report.json").stat().st_mode & 0o777)

    def test_failure_sidecar_contains_only_fixed_code_and_tool(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            status, output = self.invoke_main(root, error=RuntimeError("private transcript data"))
            self.assertEqual(1, status)
            self.assertEqual({"schema": 1, "complete": False, "error": "archive_copy_failed"}, output)
            self.assertNotIn("private transcript", (root / "report.json").read_text())
        for tool, named in [("sfdisk", {"tool": "sfdisk"}), ("private transcript", {})]:
            with self.subTest(tool=tool), tempfile.TemporaryDirectory() as temporary:
                error = MODULE.Refused("unsupported_gpt", tool)
                status, output = self.invoke_main(Path(temporary), error=error)
                self.assertEqual(1, status)
                self.assertEqual({"schema": 1, "complete": False, "error": "unsupported_gpt", **named},
                                 output)

    def test_failed_tool_reports_its_exit_status_and_what_it_said_as_a_word(self):
        def tool(said, status):
            def run(arguments, **options):
                options["stderr"].write(said)
                return SimpleNamespace(returncode=status, stdout=b"")
            return run

        for said, status, word in [
                (b"/dev/loop1p1 is apparently in use by the system; will not make a filesystem here!\n",
                 1, "in_use"),
                (b"Warning, had trouble writing out superblocks.\nmkfs.ext4: Input/output error while "
                 b"writing out and closing file system\n", 1, "io_error"),
                (b"mkfs.ext4: Cannot create filesystem with requested number of inodes while setting "
                 b"up superblock\n", 1, "too_many_inodes"),
                (b"private transcript text\n", 8, None), (b"", -9, None)]:
            with self.subTest(word=word), \
                    mock.patch.object(MODULE.subprocess, "run", side_effect=tool(said, status)), \
                    self.assertRaises(MODULE.Refused) as refused:
                MODULE.command(["/usr/sbin/mkfs.ext4", "/dev/loop1p1"])
            self.assertEqual(("filesystem_tool_failed", "mkfs.ext4", status, word),
                             (str(refused.exception), refused.exception.tool,
                              refused.exception.status, refused.exception.cause))
        with mock.patch.object(MODULE.subprocess, "run", side_effect=tool(b"Input/output error", 4)), \
                self.assertRaises(MODULE.Refused) as refused:
            MODULE.command(["/usr/sbin/e2fsck", "-n", "/dev/loop1p1"], exits={4: "source_filesystem_damaged"})
        self.assertEqual(("source_filesystem_damaged", 4, "io_error"),
                         (str(refused.exception), refused.exception.status, refused.exception.cause))

    def test_failure_sidecar_names_only_a_plausible_status_and_a_known_word(self):
        for status, word, named in [
                (1, "io_error", {"status": 1, "cause": "io_error"}),
                (-9, None, {"status": -9}),
                (256, "private transcript", {}),
                ("1", "in_use", {"cause": "in_use"}),
                (True, None, {})]:
            with self.subTest(status=status, word=word), tempfile.TemporaryDirectory() as temporary:
                error = MODULE.Refused("filesystem_tool_failed", "mkfs.ext4", status, word)
                _, output = self.invoke_main(Path(temporary), error=error)
                self.assertEqual({"schema": 1, "complete": False, "error": "filesystem_tool_failed",
                                  "tool": "mkfs.ext4", **named}, output)
        with tempfile.TemporaryDirectory() as temporary:
            error = MODULE.Refused("unsupported_gpt", "private transcript", 1, "io_error")
            _, output = self.invoke_main(Path(temporary), error=error)
            self.assertEqual({"schema": 1, "complete": False, "error": "unsupported_gpt"}, output)

    def test_identifying_leaves_no_sidecar(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            answer = {"schema": 1, "complete": True, "account": {}}
            self.assertEqual((0, answer), self.invoke_main(root, result=answer, identify=True))
            status, output = self.invoke_main(root, error=MODULE.Refused("unsupported_gpt"), identify=True)
            self.assertEqual((1, "unsupported_gpt"), (status, output["error"]))
            self.assertEqual([], list(root.iterdir()))

    def test_existing_sidecar_is_never_overwritten(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "report.json").write_bytes(b"preserved")
            status, output = self.invoke_main(root, result={"schema": 1, "complete": True})
            self.assertEqual(1, status)
            self.assertEqual("report_write_failed", output["error"])
            self.assertEqual(b"preserved", (root / "report.json").read_bytes())


if __name__ == "__main__":
    unittest.main()
