"""Our own tool that starts a sub-session: agy says of which conversation a call is and not which call, passes on what
was asked as it is, and of the answer the words alone, all of them, also when it is loaded again.

Relied on by the card of a start, which is drawn from the call and finds its answer in the last line."""
import json

from bed import start_server
from bed.client import allow
from bed.model import call, say, script
from bed.scene import OUT, Scene, read

HEARD = f"{OUT}/starts_heard.jsonl"
SERVER = "claude-manager_cm"


def start(title, prompt="Find out why."):
    return call("call_mcp_tool", ServerName=SERVER, ToolName="start_session", Arguments={"title": title, "prompt": prompt})


def heard():
    asked = [json.loads(line) for line in read(HEARD).splitlines()]
    return [one["params"] for one in asked if one.get("method") == "tools/call"]


def ends(client, since):
    """How each call ended, and its last line."""
    calls = [u for u in client.updates("tool_call_update", since) if u["status"] in ("completed", "failed")]
    return [(u["status"], str(u.get("rawOutput") or u.get("content")).splitlines()[-1]) for u in calls]


s = Scene("starts")
a = s.app()
a.answer = allow
talk, _ = s.open(a, mcp=[start_server.named(SERVER, HEARD)])

s.step("one that starts, and one that is refused")
since, _ = s.say(a, talk, script([start("Yes")], [start("No")], [say("done")]))
s.show("a call", a.updates("tool_call", since)[0], 900)
s.show("how each ended", [u for u in a.updates("tool_call_update", since) if u["status"] in ("completed", "failed")], 2000)
for (status, last), wanted, word in zip(ends(a, since), ("completed", "failed"), ('"isStarted":true', '"refusal":"signedOut"')):
    s.same("it ends as", status, wanted)
    s.has("with what came of it last", last, start_server.OUTCOME, word)
s.same("the server hears what was asked as it is", heard()[0]["arguments"], {"title": "Yes", "prompt": "Find out why."})
s.show("and beside it", heard()[0].get("_meta"), 900)
s.has("of which conversation it is", json.dumps(heard()[0]["_meta"]), talk)
s.check("and not which call", a.updates("tool_call", since)[0]["toolCallId"] not in json.dumps(heard()[0]))

s.step("two at once")
since, _ = s.say(a, talk, script([start("One"), start("Two")], [say("done")]))
s.same("both ran", sorted(one["arguments"]["title"] for one in heard()[2:]), ["One", "Two"])
s.show("how each ended", ends(a, since))

s.step("one of a subagent's")
turn = script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=script([start("Mine")], [say("it is done")]))], [say("done")])
since, _ = s.say(a, talk, turn)
s.becomes("it is heard", lambda: len(heard()), 5)
s.has("with the conversation it works for beside its own", json.dumps(heard()[4]["_meta"]), "root_conversation_id", talk)

s.step("later")
a.close()
b = s.app("b")
s.load(b, talk)
told = [u for u in b.updates("tool_call") + b.updates("tool_call_update") if start_server.OUTCOME in json.dumps(u)]
s.show("what is told of the first", told[0] if told else None, 1200)
s.same("each says what came of it", len({u["toolCallId"] for u in told}), 4)
s.end()
