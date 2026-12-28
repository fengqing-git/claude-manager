"""Checks branch.py on session files shaped like CLI 2.1.318's. Run: python3 -I test_branch.py"""

import json
import os
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
for part in ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py"):
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        exec(compile(source.read(), part, "exec"))  # noqa: S102

OLD = "11111111-2222-4333-8444-555555555555"
U1, A1, S1 = "a0000000-0000-4000-8000-000000000001", "a0000000-0000-4000-8000-000000000002", "a0000000-0000-4000-8000-000000000003"
U2, A2 = "a0000000-0000-4000-8000-000000000004", "a0000000-0000-4000-8000-000000000005"
U3 = "a0000000-0000-4000-8000-000000000006"


def row(kind, uid, parent, content=None, **extra):
    record = {"type": kind, "uuid": uid, "parentUuid": parent, "sessionId": OLD, **extra}
    if content is not None:
        record["message"] = {"role": "user" if kind == "user" else "assistant", "content": content}
    return record


def line(record):
    # The CLI writes JSON.stringify's compact form.
    return json.dumps(record, ensure_ascii=False, separators=(",", ":")) + "\n"


CONVERSATION = [
    {"type": "mode", "mode": "normal", "sessionId": OLD},
    row("user", U1, None, "one"),
    row("assistant", A1, U1, [{"type": "text", "text": "reply one"}]),
    row("system", S1, A1, subtype="turn_duration"),
    {"type": "last-prompt", "lastPrompt": "one", "leafUuid": S1, "sessionId": OLD},
    {"type": "file-history-snapshot", "messageId": U2, "snapshot": {}},
    row("user", U2, S1, [{"type": "text", "text": "two "}, {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}]),
    row("assistant", A2, U2, [{"type": "text", "text": "reply two"}]),
    {"type": "last-prompt", "lastPrompt": "two", "leafUuid": A2, "sessionId": OLD},
    row("user", U3, A2, "three"),
]


class BranchTest(unittest.TestCase):
    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        self.folder = os.path.join(handle.name, "projects", "-work")
        os.makedirs(self.folder)
        self.home = handle.name
        patcher = mock.patch.dict(os.environ, {"CLAUDE_CONFIG_DIR": handle.name})
        patcher.start()
        self.addCleanup(patcher.stop)
        self.original = os.path.join(self.folder, f"{OLD}.jsonl")
        with open(self.original, "w", encoding="utf-8") as file:
            for record in CONVERSATION:
                file.write(line(record))
        with open(self.original, "rb") as file:
            self.before = file.read()

    def copied(self, new_id):
        with open(os.path.join(self.folder, f"{new_id}.jsonl"), encoding="utf-8") as file:
            return [json.loads(text) for text in file]

    def test_rewinding_keeps_what_came_before_and_names_its_head(self):
        new_id, text, images = copy_session(self.folder, OLD, U3, "before")
        rows = self.copied(new_id)
        self.assertEqual(text, "three")
        self.assertEqual(images, 0)
        self.assertEqual([r.get("uuid") for r in rows if r.get("uuid")], [U1, A1, S1, U2, A2])
        self.assertEqual(rows[-1], {"type": "last-prompt", "lastPrompt": "two", "leafUuid": A2, "sessionId": new_id})
        self.assertEqual([r for r in rows[:-1] if r.get("type") == "last-prompt"], [])
        self.assertTrue(all(r.get("sessionId") in (None, new_id) for r in rows))

    def test_the_old_session_is_never_written(self):
        copy_session(self.folder, OLD, U2, "before")
        copy_session(self.folder, OLD, None, "all")
        with open(self.original, "rb") as file:
            self.assertEqual(file.read(), self.before)

    def test_a_prompt_with_images_says_how_many(self):
        new_id, text, images = copy_session(self.folder, OLD, U2, "before")
        self.assertEqual((text, images), ("two", 1))
        self.assertEqual(self.copied(new_id)[-1]["leafUuid"], S1)

    def test_a_prompt_comes_back_without_the_marks_of_a_paste(self):
        def pasted(words):
            return f'\n\n<pasted_content id="d590">\n{words}\n</pasted_content id="d590">\n'

        first, second = (f"{U3[:-1]}{digit}" for digit in "78")
        with open(self.original, "a", encoding="utf-8") as file:
            for record in [
                row("user", first, U3, f"why?{pasted('No route')}"),
                row("user", second, first, f"Fix it {pasted('Fix it')}"),
            ]:
                file.write(line(record))
        _, text, _ = copy_session(self.folder, OLD, first, "before")
        self.assertEqual(text, "why?\n\nNo route")
        new_id, text, _ = copy_session(self.folder, OLD, second, "before")
        self.assertEqual(text, "Fix it")
        self.assertEqual(self.copied(new_id)[-1]["lastPrompt"], "why? No route")

    def test_nothing_before_the_first_prompt_means_no_copy(self):
        self.assertEqual(copy_session(self.folder, OLD, U1, "before"), (None, "one", 0))
        self.assertEqual(os.listdir(self.folder), [f"{OLD}.jsonl"])

    def test_a_whole_copy_keeps_every_line_under_the_new_id(self):
        new_id, _, _ = copy_session(self.folder, OLD, None, "all")
        with open(os.path.join(self.folder, f"{new_id}.jsonl"), "rb") as file:
            self.assertEqual(file.read(), self.before.replace(OLD.encode(), new_id.encode()))

    def test_lines_stay_as_the_cli_wrote_them(self):
        new_id, _, _ = copy_session(self.folder, OLD, U3, "before")
        with open(os.path.join(self.folder, f"{new_id}.jsonl"), "rb") as file:
            first = file.readline()
        self.assertEqual(first, line(CONVERSATION[0]).replace(OLD, new_id).encode())

    def test_refuses_what_a_person_did_not_write_and_ids_of_other_shapes(self):
        for at in (A2, "../../etc", None, "x" * 36):
            with self.assertRaises(ValueError):
                copy_session(self.folder, OLD, at, "before")
        with self.assertRaises(ValueError):
            copy_session(self.folder, "../" + OLD, U3, "before")
        with self.assertRaises(ValueError):
            copy_session(self.folder, OLD, U3, "everything")
        self.assertEqual(os.listdir(self.folder), [f"{OLD}.jsonl"])

    def test_a_line_still_being_written_is_left_out(self):
        with open(self.original, "a", encoding="utf-8") as file:
            file.write('{"type":"user","uuid":"half')
        new_id, _, _ = copy_session(self.folder, OLD, None, "all")
        with open(os.path.join(self.folder, f"{new_id}.jsonl"), "rb") as file:
            self.assertEqual(file.read(), self.before.replace(OLD.encode(), new_id.encode()))

    def test_a_cut_missing_from_the_file_leaves_no_copy(self):
        lost = "a0000000-0000-4000-8000-0000000000ff"
        with open(self.original, "a", encoding="utf-8") as file:
            file.write(line(row("user", "a0000000-0000-4000-8000-000000000007", lost, "orphan")))
        with self.assertRaises(ValueError):
            copy_session(self.folder, OLD, "a0000000-0000-4000-8000-000000000007", "before")
        self.assertEqual(os.listdir(self.folder), [f"{OLD}.jsonl"])

    def test_refuses_a_link_where_the_session_file_should_be(self):
        link = os.path.join(self.folder, "22222222-2222-4333-8444-555555555555.jsonl")
        os.symlink(self.original, link)
        with self.assertRaises(OSError):
            copy_session(self.folder, "22222222-2222-4333-8444-555555555555", U3, "before")

    def test_file_checkpoints_are_shared_with_the_copy(self):
        backups = os.path.join(self.home, "file-history", OLD)
        os.makedirs(backups)
        with open(os.path.join(backups, "abc@v1"), "w") as file:
            file.write("v1")
        os.symlink("/etc/passwd", os.path.join(backups, "sneaky@v1"))
        new_id, _, _ = copy_session(self.folder, OLD, U3, "before")
        mine = os.path.join(self.home, "file-history", new_id)
        self.assertEqual(sorted(os.listdir(mine)), ["abc@v1"])
        with open(os.path.join(mine, "abc@v1")) as file:
            self.assertEqual(file.read(), "v1")

    def test_answers_on_the_wire_without_paths(self):
        sent = []
        with mock.patch.dict(globals(), {"project_folder": lambda cwd: self.folder}):
            answer_copy(sent.append, "r-1", {"id": OLD, "at": U3, "mode": "before"})
        self.assertEqual(sent[0]["type"], "session_copied")
        self.assertEqual((sent[0]["prompt"], sent[0]["images"]), ("three", 0))
        self.assertTrue(SESSION_ID.fullmatch(sent[0]["id"]))
        self.assertNotIn(self.folder, json.dumps(sent))


if __name__ == "__main__":
    unittest.main()
