"""A subagent: its tools and what is asked for them come with the conversation's own, by a number with a colon;
what it says does not.

Relied on by the engine, which shows a subagent's tools below it."""
from bed.model import call, pause, run, say, script
from bed.scene import Scene

s = Scene("sub")
a = s.app()
talk, _ = s.open(a)
inner = script([say("child speaks"), run("echo from child")], [say("child result")])
since, end = s.say(a, talk, script(
    [call("invoke_subagent", TypeName="self", Role="Helper", Prompt=inner)], [say("waiting"), pause(1)], [say("parent done")]))
calls = a.updates("tool_call", since)
s.same("both tools are told", [c["name"] for c in calls], ["invoke_subagent", "run_command"])
s.same("only the subagent's has a colon in its number", [":" in c["toolCallId"] for c in calls], [False, True])
s.same("the person is asked for its command", [q["toolCall"]["title"] for q in a.questions(since)], ["echo from child"])
s.check("what it says is not told", "child speaks" not in a.said(since) and "child result" not in a.said(since))
s.check("the model hears of it", any("child result" in str(body["contents"][-1]) for body in s.model.talks()))
s.same("the turn ends once it is done", end["stopReason"], "end_turn")
s.same("it is no conversation of its own in the list", len(a.ask("session/list", {})["result"]["sessions"]), 1)
s.tell(a)
s.end()
