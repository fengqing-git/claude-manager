"""A conversation and its fork: whichever is deleted, the other one is whole, with what subagents did in it.

Relied on by deleting a conversation (crates/cm-instance/src/agy/conversations.py) and by rewinding, which leaves two."""
import os

from bed import ours
from bed.model import call, pause, run, say, script
from bed.scene import CLI, WORK, Scene


def children(name):
    folder = f"{CLI}/brain/{name}/.system_generated/subagents"
    return sorted(os.listdir(folder)) if os.path.isdir(folder) else []


def files(name):
    base = f"{CLI}/brain/{name}"
    return sorted(os.path.relpath(os.path.join(at, one), base) for at, _, ones in os.walk(base) for one in ones)


def fork(client, name, step):
    asked = {"sessionId": name, "cwd": WORK, "mcpServers": [],
             "_meta": {"jetbrains": {"air": {"fork": {"messageId": step}}}}}
    return client.ask("session/fork", asked)["result"]["sessionId"]


def last_step(name):
    return ours.ask("past", conversation=name)[-2]["steps"][-1][0]


def told(name):
    lines = ours.ask("past", conversation=name)
    updates = [one["params"]["update"] for one in lines if one.get("method") == "session/update"]
    return [one["content"]["text"] for one in updates if one["sessionUpdate"] == "agent_message_chunk"]


s = Scene("deleting_forks", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
inner = script([say("CHILD-SPEAKS"), run("echo CHILD-RUNS")], [say("CHILD-RESULT")])
s.say(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=inner)], [say("waiting"), pause(1)],
                      [say("FIRST-ANSWER")], before="First words. "))
a.close()
b = s.app("b")
s.load(b, talk)
one, two = (fork(b, talk, f"step-{last_step(talk)}") for _ in range(2))
s.say(b, one, script([say("FORK-ANSWER")], before="On in the fork. "))
s.say(b, two, script([say("SECOND-FORK-ANSWER")], before="On in the other. "))
b.close()
child = [name.removesuffix(".json") for name in children(talk)]
s.same("it has a subagent", len(child), 1)
s.show("files of the subagent's", files(child[0]))
s.show("which the forks name", {name[:8]: children(name) for name in (one, two)})
s.show("files of a fork", files(one))
before = {name: told(name) for name in (talk, two)}
s.show("what was said", before)

s.step("a fork goes")
s.same("it goes", ours.ask("clean", conversation=one), [{"wasThere": True}, {"isDone": True}])
s.same("the first one is whole", told(talk), before[talk])
s.check("with its subagent's", bool(files(child[0])) and os.path.exists(f"{CLI}/conversations/{child[0]}.db"))
s.same("and so is the other fork", told(two), before[two])

s.step("the first one goes")
s.same("it goes", ours.ask("clean", conversation=talk), [{"wasThere": True}, {"isDone": True}])
s.same("the fork is whole", told(two), before[two])
c = s.app("c")
s.load(c, two)
s.say(c, two, script([say("AGAIN")], before="Once more. "))
c.close()
s.same("and goes on", told(two)[-1], "AGAIN")
s.end()
