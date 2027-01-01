"""The model's error comes after a command, with a second message waiting: here both are answered. `stuck2` has the
case where one is not.

Relied on by the engine, which only gives a message up when nothing comes at all."""
from bed.model import fail, run, say, script
from bed.scene import Scene, running, until

s = Scene("stuck")
a = s.app()
talk, _ = s.open(a)
first = s.begin(a, talk, script([run("sleep 2")], [fail(400, "bad request of the bed", "INVALID_ARGUMENT")]))
until(lambda: running("sleep 2"))
second = s.begin(a, talk, script([say("second answered")]))
s.check("the first ends", bool(a.end_of(first, 15)))
s.check("so does the second", bool(a.end_of(second, 15)))
s.same("and the next one goes as any", s.say(a, talk, script([say("third answered")]))[1]["stopReason"], "end_turn")
s.end()
