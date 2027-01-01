"""Conversations that cannot be read: none of them is said to be gone, and none is deleted.

Relied on by the list of conversations and by looking at an old one (crates/cm-instance/src/agy/conversations.py)."""
import os

from bed import ours
from bed.model import say, script
from bed.scene import CLI, WORK, Scene

s = Scene("unreadable", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
one, _ = s.open(a)
s.say(a, one, script([say("ONE")], before="First. "))
two, _ = s.open(a)
s.say(a, two, script([say("TWO")], before="Second. "))
a.close()
folder = f"{CLI}/conversations"
there = ours.ask("look")[-2]["there"]


def problems(name):
    asked = {"look": {}, "past": {"conversation": name}, "fork": {"conversation": name, "cwd": WORK},
             "clean": {"conversation": name}}
    return {word: ours.ask(word, **given)[-1].get("problem") for word, given in asked.items()}


unreadable = dict.fromkeys(("look", "past", "fork", "clean"), "unreadable")
s.step("the folder may not be read")
os.chmod(folder, 0)
s.same("nobody can say", problems(one), unreadable)
os.chmod(folder, 0o700)
s.step("it is a link that leads nowhere just now")
os.rename(folder, f"{CLI}/away")
os.symlink("/nowhere/conversations", folder)
s.same("nobody can say", problems(one), unreadable)
os.unlink(folder)
os.rename(f"{CLI}/away", folder)
s.same("all are there", ours.ask("look")[-2]["there"], there)

s.step("one file is damaged")
path = f"{folder}/{two}.db"
with open(path, "rb") as file:
    data = file.read()
for name, content in (("others' words", b"no database" * 1000), ("half of it", data[:len(data) // 2]), ("nothing", b"")):
    with open(path, "wb") as file:
        file.write(content)
    s.same(f"{name}: it is there", ours.ask("look")[-2]["there"], there)
    s.same(f"{name}: and agy does not tell it", ours.ask("past", conversation=two)[-1]["problem"], "refused")
s.same("the other one is told", ours.ask("past", conversation=one)[-1], {"isDone": True})

s.step("it is gone")
os.unlink(path)
s.same("it is no more", ours.ask("look")[-2]["there"], [one])
s.same("and that is said", ours.ask("past", conversation=two)[-1]["problem"], "missing")
s.end()
