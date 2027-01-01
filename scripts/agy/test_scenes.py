"""Offline tests: `python3 -I -m unittest discover -s scripts/agy -p 'test_*.py'`.

Of the scenes only what can be seen without running them, which needs Linux and agy itself."""

import contextlib
import io
import json
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import box  # noqa: E402
import scenes  # noqa: E402
from bed import client, model  # noqa: E402

# Addresses, accounts and folders that are not made up.
PRIVATE = re.compile(
    r"\b(?!127\.0\.0\.1\b)\d{1,3}(?:\.\d{1,3}){3}\b"
    r"|[\w.+-]+@(?!example\.com\b)[\w-]+\.\w+"
    r"|/(?:Users|home)/(?!me\b|lab\b)\w+"
)


class Written(unittest.TestCase):
    def test_each_says_what_it_looks_at_and_who_relies_on_it(self):
        for name in scenes.every():
            with self.subTest(name):
                looks, relies = scenes.about(name)
                self.assertRegex(looks, r"\w.*\.$")
                self.assertRegex(relies, r"\w.*\.$")

    def test_each_goes_by_its_own_name_and_checks_something(self):
        for name in scenes.every():
            with self.subTest(name):
                source = scenes.source(name)
                self.assertRegex(source, rf'(Scene|tried|rules_in_two)\("{name}"')
                self.assertRegex(source, r"\bs\.(check|same|has)\(|\btried\(")

    def test_nothing_in_them_is_somebodys(self):
        for path in sorted(scenes.HERE.rglob("*.py")):
            self.assertEqual(PRIVATE.findall(path.read_text(encoding="utf-8")), [], path.name)

    def test_the_box_has_no_network_and_a_name_of_its_own(self):
        line = box.words(Path("package"), Path("home"), "true")
        self.assertIn("--unshare-all", line)
        self.assertNotIn("--share-net", line)
        self.assertEqual(line[line.index("--hostname") + 1], box.NAME)
        self.assertEqual(line[line.index("AGY_CLI_FORCE_FILE_TOKEN_STORAGE") + 1], "true")


class Rehearse(unittest.TestCase):
    """The order of things, with scenes that say what they are told to."""

    def rehearse(self, goes):
        """`goes`: by scene, what each go at it gets wrong."""
        def play(name, package, folder, archive):
            self.played.append(name)
            return scenes.Result(name, 1.0, goes[name].pop(0), Path(self.folder.name, f"{folder.name}.txt"))

        self.played = []
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        with mock.patch.object(scenes, "play", play), mock.patch.object(scenes, "source", lambda name: "# alone\n"), \
                mock.patch.object(scenes, "about", lambda name: ("It looks.", "the engine.")), \
                contextlib.redirect_stdout(io.StringIO()) as said:
            results = scenes.rehearse(Path("package"), Path(self.folder.name), sorted(goes))
        return results, said.getvalue()

    def test_a_scene_that_goes_wrong_once_is_only_slow(self):
        results, said = self.rehearse({"one": [["late"], []], "two": [[]]})
        self.assertEqual([result.wrong for result in results], [[], []])
        self.assertIn("2 of 2 scenes", said)

    def test_one_that_goes_wrong_twice_is_explained(self):
        results, said = self.rehearse({"one": [["late"], ["it is gone"]], "two": [[]]})
        self.assertEqual(results[0].wrong, ["it is gone"])
        for words in ("no longer so: it is gone", "relied on by the engine.", "1 of 2 scenes"):
            self.assertIn(words, said)


class Left(unittest.TestCase):
    def test_a_name_that_nobody_has_looked_at_is_told(self):
        with tempfile.TemporaryDirectory() as folder:
            home, out = Path(folder, "home"), Path(folder, "out")
            out.mkdir()
            self.assertEqual(scenes.left_by(home, out), [])
            for name in ("antigravity-cli/brain", "antigravity-cli/hooks", "antigravity-cli/AGENTS.md", "config/new"):
                (home / ".gemini" / name).mkdir(parents=True)
            self.assertEqual(scenes.left_by(home, out), ["antigravity-cli/AGENTS.md", "antigravity-cli/hooks", "config/new"])
            (out / "put.txt").write_text("antigravity-cli/AGENTS.md\n")
            self.assertEqual(scenes.left_by(home, out), ["antigravity-cli/hooks", "config/new"])


class Script(unittest.TestCase):
    def body(self, *contents):
        return {"contents": [{"role": "user", "parts": parts} for parts in contents]}

    def test_the_model_does_what_the_last_script_says_one_step_at_a_time(self):
        words = [{"text": f"<USER_REQUEST>\n{model.script([model.run('ls')], [model.say('done')], before='Now. ')}\n"}]
        answer = [{"functionResponse": {"name": "run_command", "response": {}}}]
        self.assertEqual(model.follow(self.body(words)), [model.run("ls")])
        self.assertEqual(model.follow(self.body(words, answer)), [model.say("done")])
        self.assertIn("end of script", model.follow(self.body(words, answer, answer))[0]["say"])
        self.assertIn("No script", model.follow(self.body([{"text": "hello"}]))[0]["say"])
        title = {"systemInstruction": {"parts": [{"text": "You are a title generator."}]}, **self.body(words)}
        self.assertEqual(model.follow(title), [model.say("Bed title")])

    def test_a_question_gets_the_option_of_the_kind(self):
        options = [{"optionId": "yes", "kind": "allow_once"}, {"optionId": "no", "kind": "reject_once"}]
        asked = {"method": "session/request_permission", "params": {"options": options}}
        chosen = [answer(asked)["result"]["outcome"].get("optionId") for answer in (client.allow, client.refuse)]
        self.assertEqual(chosen, ["yes", "no"])
        self.assertEqual(client.choose("allow_always")(asked)["result"]["outcome"], {"outcome": "cancelled"})
        self.assertIn("error", client.allow({"method": "fs/read_text_file"}))
        json.dumps(client.INIT)


if __name__ == "__main__":
    unittest.main()
