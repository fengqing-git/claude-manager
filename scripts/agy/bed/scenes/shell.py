"""agy's own commands: a conversation is deleted with the words in this order, even while a turn goes on in it, and
what is left of it then.

Relied on by deleting a conversation, by the list of models and by the quota."""
import subprocess

from bed.model import run, say, script
from bed.scene import CLI, HOME, Scene, running, until

s = Scene("shell")
a = s.app()
kept, gone = s.open(a)[0], s.open(a)[0]
s.say(a, kept, script([say("one")], before="Hello there. "))
s.say(a, gone, script([say("two")], before="Other chat. "))


def files(talk):
    found = subprocess.run(["find", f"{HOME}/.gemini", "-name", f"*{talk}*"], capture_output=True, text=True).stdout
    return sorted(line.removeprefix(f"{CLI}/") for line in found.splitlines())


s.show("its files", files(gone))
s.same("it is not found with the words the other way round", s.command("conversations", "clean", gone, "--yes")[0], 1)
turn = s.begin(a, gone, script([run("sleep 3")], [say("still there")]))
until(lambda: running("sleep 3"))
s.same("it is deleted even while somebody is at work in it", s.command("conversations", "clean", "--yes", gone)[0], 0)
s.same("whose turn ends as any", a.end_of(turn)["result"]["stopReason"], "end_turn")
a.close()
s.check("it is off the list", gone not in s.command("conversations", "list")[1])
s.check("the other one is not", kept in s.command("conversations", "list")[1])
s.show("what is left of it", files(gone))
s.check("no conversation is", not any(name.startswith("conversations/") for name in files(gone)))

s.step("other commands")
s.same("how it is signed in", s.command("login", "--status"), (0, "Signed in via Gemini API key (GEMINI_API_KEY).\n"))
code, models = s.command("models")
s.check("the models, one a line", code == 0 and any("\t" in line for line in models.splitlines()))
code, said = s.command("usage", "--json")
s.check("there is no quota with a key", code != 0 and "not available with a Gemini API key" in said)
s.end()
