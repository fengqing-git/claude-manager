"""One that another program has open: that is seen while it is at work and for half a minute after, and then no more.

Relied on by deleting (crates/cm-instance/src/agy/conversations.py), which can only refuse what it sees."""
# slow: agy closes the file after half a minute
import os

from bed import ours
from bed.model import say, script
from bed.scene import CLI, WORK, Scene, until
from bed.terminal import begin

s = Scene("idleopen", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("ONE")], before="First. "))


def seen():
    return ours.ask("open", conversation=talk)[0]


nobody = {"inTerminal": False, "elsewhere": False}
s.same("it is seen at once", seen(), {"inTerminal": False, "elsewhere": True})
s.same("and not deleted", ours.ask("clean", conversation=talk)[-1]["problem"], "open")
until(lambda: seen() == nobody, 60)
s.same("idle, nobody can tell", seen(), nobody)
s.same("it goes on nonetheless", s.say(a, talk, script([say("TWO")], before="Second. "))[1]["stopReason"], "end_turn")
s.same("and is seen again", seen(), {"inTerminal": False, "elsewhere": True})
until(lambda: seen() == nobody, 60)
s.same("deleted then, it is gone", ours.ask("clean", conversation=talk)[0], {"wasThere": True})
s.same("the other program answers", s.say(a, talk, script([say("THREE")], before="Third. "))[1]["stopReason"], "end_turn")
s.check("and nothing comes back", not os.path.exists(f"{CLI}/conversations/{talk}.db"))
a.close()

s.step("a terminal")
a = s.app("again")
talk, _ = s.open(a)
s.say(a, talk, script([say("ONE")], before="First. "))
a.close()
screen = begin("--conversation", talk, env=s.key)
screen.look(35)
s.same("is seen however long it is idle", seen()["inTerminal"], True)
screen.close()
s.end()
