"""A turn that fails is over at once, and its subagents work on: one may ask later, and calls the model on again.

Relied on by the engine, which keeps them, and the cards of those that ask."""
from bed.client import allow, refuse, until
from bed.model import call, fail, pause, run, say, script
from bed.scene import Scene

BAD = fail(400, "bad request of the bed", "INVALID_ARGUMENT")


def off(role, *turns):
    return call("invoke_subagent", TypeName="self", Role=role, Prompt=script(*turns))


def late(client, since):
    """What the subagent's call came to."""
    calls = [u for u in client.updates("tool_call_update", since) if ":" in u["toolCallId"]]
    return calls[-1]["status"] if calls else None


s = Scene("subfail")
a = s.app()
talk, _ = s.open(a)

s.step("one that is refused what it wants")
a.answer = refuse
since, end = s.say(a, talk, script([off("Late", [pause(1), run("echo late")], [say("late result")])], [BAD], [say("never")]))
s.same("the turn is over", end["stopReason"], "end_turn")
s.same("before it asks", a.questions(since), [])
s.check("it asks behind that", until(lambda: a.questions(since)))
s.becomes("and is over", lambda: late(a, since), "failed")
asked = len(s.model.asked)
until(lambda: len(s.model.asked) > asked, 3)
s.same("the model hears nothing of it", len(s.model.asked), asked)

s.step("one that may")
a.answer = allow
since, end = s.say(a, talk, script([off("Late", [pause(1), run("echo late")], [say("late result")])], [BAD]))
s.same("the turn is over", end["stopReason"], "end_turn")
s.becomes("it does what it wanted behind that", lambda: late(a, since), "completed")
s.check("and the model is called on again", until(lambda: a.said(since).count("agent executor error") == 2))
since, end = s.say(a, talk, script([say("next")]))
s.same("the next one goes as any", (a.said(since).split(), end["stopReason"]), (["next"], "end_turn"))
s.end()
