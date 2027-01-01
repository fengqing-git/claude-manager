"""A copy that ends at a turn, made by a program of its own while the app has the first one open: neither loses
anything, and nobody has the copy open once it is there.

Relied on by rewinding and by forking (crates/cm-instance/src/agy/conversations.py)."""
from bed import ours
from bed.model import call, run, say, script
from bed.scene import CLI, WORK, Scene


def told(name):
    updates = [one["params"]["update"] for one in ours.ask("past", conversation=name) if one.get("method") == "session/update"]
    return [one["content"]["text"] for one in updates if one["sessionUpdate"] == "agent_message_chunk"]


def row(name):
    return next((one for one in ours.ask("look") if one.get("conversation") == name), {})


s = Scene("rewinding", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("ONE")], before="First words. "))
s.say(a, talk, script([run("echo RUN-IN-TWO")], [say("TWO")], before="Second words. "))
second = [update["messageId"] for update in a.updates("agent_message_chunk")][-1]
s.say(a, talk, script([say("THREE")], before="Third words. "))
step = int(second.removeprefix("step-"))

s.step("up to the second answer, while the app has it open")
made = ours.ask("fork", conversation=talk, step=step, cwd=WORK)
copy = made[0].get("fork")
s.same("it is made", (made[-1], copy != talk), ({"isDone": True}, True))
s.same("nobody has it open", ours.ask("open", conversation=copy)[0], {"inTerminal": False, "elsewhere": False})
s.same("two answers are in it", told(copy), ["ONE", "TWO"])
listed = row(copy)
s.show("how it is listed", listed)
s.same("in the folder of the first one", listed["cwd"], WORK)
s.say(a, talk, script([say("FOUR")], before="Fourth words. "))
s.same("the first one goes on", told(talk), ["ONE", "TWO", "THREE", "FOUR"])

reader = s.app("reader", env={**s.key, "CM_AGY_READS": "1"})
s.load(reader, copy)
s.same("nor has one who only reads it here", ours.ask("open", conversation=copy)[0], {"inTerminal": False, "elsewhere": False})
s.same("it is not deleted under them", ours.ask("clean", conversation=copy)[-1]["problem"], "open")
reader.close()

s.step("the app opens the copy")
b = s.app("b")
s.load(b, copy)
s.same("which is seen", ours.ask("open", conversation=copy)[0], {"inTerminal": False, "elsewhere": True})
s.say(b, copy, script([say("OTHER-THREE")], before="Other third words. "))
s.same("it goes on by itself", told(copy), ["ONE", "TWO", "OTHER-THREE"])
s.same("where it was", row(copy)["cwd"], WORK)
s.same("the first one has none of it", told(talk), ["ONE", "TWO", "THREE", "FOUR"])
known = [words for words in ("First", "Second", "Third", "Fourth", "Other third") if f"{words} words. " in str(s.model.talks()[-1]["contents"])]
s.same("nor does its model know of it", known, ["First", "Second", "Other third"])

s.step("all of it")
whole = ours.ask("fork", conversation=talk, cwd=WORK)[0]["fork"]
s.same("a copy of all", told(whole), ["ONE", "TWO", "THREE", "FOUR"])
s.same("a step that is none is refused", ours.ask("fork", conversation=talk, step=9999, cwd=WORK)[-1]["problem"], "refused")
s.same("and leaves nothing", sum("conversation" in one for one in ours.ask("look")), 3)
a.close()
b.close()
s.end()
