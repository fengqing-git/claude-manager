"""Back to the message behind a turn that an error ended, after the model had said something in it.

Relied on by rewinding (crates/cm-instance/src/agy/conversations.py): the message is known by the last step before
it, which is what the model said, and the error has a step of its own behind that."""
from bed import ours
from bed.model import fail, run, say, script
from bed.scene import WORK, Scene


def told(name):
    updates = [one["params"]["update"] for one in ours.ask("past", conversation=name) if one.get("method") == "session/update"]
    return [(one.get("messageId"), one["content"]["text"].strip()[:7]) for one in updates if one["sessionUpdate"] == "agent_message_chunk"]


s = Scene("failedturn", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("ONE")], before="First. "))
refused = fail(400, "The request is not valid.", "INVALID_ARGUMENT")
s.say(a, talk, script([say("PART"), run("echo a")], [refused], before="Second. "))
s.say(a, talk, script([say("THREE")], before="Third. "))
s.say(a, talk, script([say("PART"), run("echo b")], [say("FOUR")], before="Fourth. "))
whole = [("step-1", "ONE"), ("step-3", "PART"), ("step-5", "⚠ agent"), ("step-7", "THREE"), ("step-9", "PART"), ("step-11", "FOUR")]
s.same("all of it", told(talk), whole)


def upto(step):
    made = ours.ask("fork", conversation=talk, step=step, cwd=WORK)
    return told(made[0]["fork"]) if "fork" in made[0] else made


s.same("back to the message behind the error", upto(3), whole[:3])
s.same("the same by the error's own step", upto(5), whole[:3])
s.same("back to the one behind that", upto(7), whole[:4])
s.same("the last one goes along to its end", upto(9), whole)
a.close()
s.end()
