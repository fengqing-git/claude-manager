"""Commands in the background: the turn lasts until they are done, and to stop it stops them.

Relied on by the engine, which says that somebody is at work until the turn ends."""
from bed.model import run, say, script
from bed.scene import Scene, running, until

s = Scene("back")
a = s.app()
talk, _ = s.open(a)
since, end = s.say(a, talk, script([run("for i in 1 2 3 4; do echo tick $i; sleep 1; done", 500)], [say("left it")]))
s.has("the model hears at once that it goes on", s.model.outputs()[0], "background task", "tick 1")
s.same("the turn ends once it is over", running("echo tick"), [])
s.same("the model spoke when it left it and when it was done", len(a.updates("agent_message_chunk", since)), 2)
s.same("the turn ends by itself", end["stopReason"], "end_turn")

s.step("one that never ends")
since = len(a.seen)
turn = s.begin(a, talk, script([run("sleep 500", 500, IsDaemon=True)], [say("daemon on")]))
until(lambda: a.said(since))
s.check("it runs", bool(running("sleep 500")))
a.tell("session/cancel", {"sessionId": talk})
s.check("to stop ends the turn", bool(a.end_of(turn)))
s.becomes("and the command", lambda: running("sleep 500"), [])
s.tell(a)
s.end()
