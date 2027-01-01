"""What is seen of a command while it runs, and of a subagent's when the person stops.

Relied on by the engine, which shows how long a command runs instead of what it prints."""
import time

from bed.model import call, run, say, script
from bed.scene import Scene, running, until

s = Scene("live")
a = s.app()
talk, _ = s.open(a)
since, _ = s.say(a, talk, script([run("for i in 1 2 3; do echo tick $i; sleep 1; done; exit 3", 60000)], [say("done")]))
updates = a.updates("tool_call_update", since)
s.same("nothing it prints comes before it ends", [u["status"] for u in updates if u.get("content")], ["completed"])
s.same("then all of it, and how it ended", (updates[-1]["rawOutput"]["exit_code"], updates[-1]["rawOutput"]["output"].count("tick")), (3, 3))

s.step("a subagent's command, stopped")
inner = script([run("sleep 300", 60000)], [say("r")])
turn = s.begin(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=inner)], [say("waiting")]))
s.check("it runs", bool(until(lambda: running("sleep 300"))))
time.sleep(0.5)
a.tell("session/cancel", {"sessionId": talk})
s.same("the turn says it was stopped", a.end_of(turn)["result"]["stopReason"], "cancelled")
s.becomes("the command is gone as well", lambda: running("sleep 300"), [], 5)
s.end()
