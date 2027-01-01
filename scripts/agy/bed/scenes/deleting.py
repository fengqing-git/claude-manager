"""A conversation that is deleted: agy's own command leaves words behind, and our program none. One that is open is
left alone, and the others stay whole.

Relied on by deleting a conversation (crates/cm-instance/src/agy/conversations.py)."""
import json
import os
import subprocess
import sys

from bed import ours
from bed.model import call, pause, run, say, script
from bed.scene import CLI, HOME, WORK, Scene, read
from bed.terminal import ENTER, begin, type_in


def where(words):
    done = subprocess.run(["grep", "-rlaF", words, HOME], capture_output=True, text=True)
    return sorted(path.replace(f"{HOME}/.gemini/antigravity-cli/", "") for path in done.stdout.splitlines())


def named(name):
    return sorted(path for path in (os.path.join(base, one) for base, folders, files in os.walk(HOME)
                                    for one in folders + files) if name in path)


s = Scene("deleting", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
stays, _ = s.open(a)
s.say(a, stays, script([say("OTHER-ANSWER")], before="OTHER-WORDS "))
talk, _ = s.open(a)
inner = script([say("CHILD-SPEAKS"), run("echo CHILD-RUNS")], [say("CHILD-RESULT")])
s.say(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=inner)], [say("waiting"), pause(1)],
                      [say("APP-ANSWER")], before="APP-WORDS "))
s.same("one the app has open is left alone", ours.ask("clean", conversation=talk)[-1]["problem"], "open")
a.close()
screen = begin(env=s.key)
s.check("one of the terminal's", type_in(screen, "TERMINAL-WORDS \\\"and more", "No script. You said:"))
s.check("with more in it", type_in(screen, "TERMINAL-AGAIN", "No script. You said:"))
listed = [one["conversation"] for one in ours.ask("look") if "conversation" in one]
own = next(one for one in listed if one not in (stays, talk))
s.show("who has the file of what was typed", [pid for pid in os.listdir("/proc") if pid.isdigit() and any(
    os.path.realpath(f"/proc/{pid}/fd/{fd}").endswith("history.jsonl") for fd in os.listdir(f"/proc/{pid}/fd"))])
s.same("is left alone while it is open there", ours.ask("clean", conversation=own)[-1]["problem"], "inTerminal")
s.check("words of it are in many places", len(where("TERMINAL-WORDS")) > 4)

s.step("while the terminal goes on")
s.same("the app's goes", ours.ask("clean", conversation=talk), [{"wasThere": True}, {"isDone": True}])
for words in ("APP-WORDS", "APP-ANSWER", "CHILD-SPEAKS", "CHILD-RUNS", "CHILD-RESULT", talk):
    s.same(f"nothing has {words if words != talk else 'its name'}", where(words), [])
s.same("nor is called by it", named(talk), [])
s.check("the terminal goes on", type_in(screen, "TERMINAL-THIRD", "No script. You said:"))
s.same("what is typed is still written down", [json.loads(line)["display"] for line in read(f"{CLI}/history.jsonl").splitlines()][-1], "TERMINAL-THIRD")
s.check("and is left", screen.close())

s.step("the terminal's")
s.same("goes too", ours.ask("clean", conversation=own), [{"wasThere": True}, {"isDone": True}])
for words in ("TERMINAL-WORDS", "TERMINAL-AGAIN", "TERMINAL-THIRD", own):
    s.same(f"nothing has {words if words != own else 'its name'}", where(words), [])
s.same("nor is called by it", named(own), [])
s.same("again there is nothing", ours.ask("clean", conversation=own), [{"wasThere": False}, {"isDone": True}])

s.step("the other one")
s.same("is all that is listed", [one["conversation"] for one in ours.ask("look") if "conversation" in one], [stays])
b = s.app("b")
since, _ = s.load(b, stays)
s.same("and whole", b.said(since), "OTHER-ANSWER")
b.close()
s.show("runs of agy later", s.command("models")[0])
s.same("nothing brings them back", where("APP-WORDS") + where("TERMINAL-WORDS") + where(talk) + where(own), [])

s.step("while nobody is signed in")
ours.launcher({})
s.configure(modelProvider="")
s.same("it goes as well", ours.ask("clean", conversation=stays), [{"wasThere": True}, {"isDone": True}])
s.same("nothing has its words", where("OTHER-WORDS"), [])
s.end()
