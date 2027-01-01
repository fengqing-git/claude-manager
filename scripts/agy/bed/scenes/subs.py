"""Several subagents: nobody hears whose number is whose, nor when one is done; one that is refused something is over,
and so is one that the model ends.

Relied on by the engine, which calls one by its name only where there is no doubt, and counts who is at work."""
from bed.client import allow, refuse, until
from bed.model import call, pause, run, say, script
from bed.scene import Scene


def off(role, *turns):
    return call("invoke_subagent", TypeName="self", Role=role, Prompt=script(*turns))


def once(name, wait=0):
    return [pause(wait), run(f"echo {name}")], [say(f"{name} result")]


def told(client, since):
    """What each call was, and whose."""
    calls = client.updates("tool_call", since)
    return [((u["rawInput"] or {}).get("CommandLine", u["name"]), u["toolCallId"].rpartition(":")[0]) for u in calls]


def bad_refused(message):
    return refuse(message) if "bad" in str(message) else allow(message)


s = Scene("subs")
a = s.app()
talk, _ = s.open(a)

s.step("the second one is quicker")
since, _ = s.say(a, talk, script([off("Slow", *once("slow", 2)), off("Quick", *once("quick"))], [say("waiting"), pause(1)],
                                 [say("one")], [say("both")]))
calls = told(a, since)
s.same("the order of their calls is not theirs", [what for what, _ in calls],
       ["invoke_subagent", "invoke_subagent", "echo quick", "echo slow"])
s.check("no answer has a number of theirs", not any(number in str(u) for u in a.updates("tool_call_update", since)
                                                   for _, number in calls[2:] if ":" not in u["toolCallId"]))

s.step("one of theirs sends off its own")
since, _ = s.say(a, talk, script([off("Child", [run("echo child")], [off("Deep", *once("deep"))], [say("waits"), pause(1)],
                                      [say("child result")])], [say("waiting"), pause(1)], [say("done")]))
calls = told(a, since)
s.same("nobody hears that it was sent off", [what for what, _ in calls], ["invoke_subagent", "echo child", "echo deep"])
s.check("nor whose it is", calls[1][1] != calls[2][1])

s.step("one is refused what it wants")
a.answer = bad_refused
since, end = s.say(a, talk, script([off("Bad", *once("bad")), off("Good", *once("good", 2))], [say("waiting"), pause(1)],
                                   [say("more")]))
# Called on again it says once more what it said last.
s.same("the model hears of the other alone", (a.said(since).split(), end["stopReason"]), (["waiting"] * 2, "end_turn"))
since, end = s.say(a, talk, script([off("Bad", *once("bad"))], [say("waiting"), pause(1)], [say("more")]))
s.same("without another the turn ends", (a.said(since).split(), end["stopReason"]), (["waiting"], "end_turn"))

s.step("the model ends them")
since, end = s.say(a, talk, script([off("Long", [run("sleep 30", 20000)], [say("long result")])],
                                   [pause(1), call("manage_subagents", Action="kill_all")], [say("ended"), pause(1)],
                                   [say("never")]))
failed = [u["toolCallId"] for u in a.updates("tool_call_update", since) if u["status"] == "failed"]
s.check("its call is told to have failed", len(failed) == 1 and ":" in failed[0])
s.same("and nothing comes behind that", (a.said(since).split(), end["stopReason"]), (["ended"], "end_turn"))

s.step("the model ends one that asks")
a.answer = lambda message: None
since = len(a.seen)
turn = s.begin(a, talk, script([off("Asker", *once("asker"))], [pause(1), call("manage_subagents", Action="kill_all")],
                               [say("ended"), pause(1)], [say("never")]))
s.check("it asks", until(lambda: a.questions(since)))
s.check("its call is told to have failed, and no word of what it asked",
        until(lambda: any(u["status"] == "failed" for u in a.updates("tool_call_update", since))))
number = [m["id"] for m in a.seen[since:] if m.get("method") == "session/request_permission"][0]
a.send({"id": number, "result": {"outcome": {"outcome": "cancelled"}}})
s.same("an answer behind that does nothing", (a.end_of(turn)["result"]["stopReason"], a.said(since).split()),
       ("end_turn", ["ended"]))
a.answer = allow
since, end = s.say(a, talk, script([say("next")]))
s.same("the next one goes as any", (a.said(since).split(), end["stopReason"]), (["next"], "end_turn"))
s.end()
