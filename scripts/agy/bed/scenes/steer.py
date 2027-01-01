"""The person says something while the turn goes on: the model reads it at its next step, within the same turn; when
there is no next step, the second message begins one.

Relied on by the engine's sending at once."""
import json
import time

from bed.model import pause, run, say, script
from bed.scene import Scene, running, until

s = Scene("steer")
a = s.app()
talk, _ = s.open(a)
first = s.begin(a, talk, script([run("sleep 2; echo first", 60000)], [say("after the tool")], [say("extra")]))
until(lambda: running("sleep 2"))
second = s.begin(a, talk, "STEERED WORDS")
s.same("both end by themselves", [a.end_of(turn)["result"]["stopReason"] for turn in (second, first)], ["end_turn"] * 2)
saw = next(body["contents"] for body in s.model.talks() if "STEERED" in json.dumps(body))
s.has("the model reads it right after the command", saw[-2:], "first", "STEERED WORDS")

s.step("while the model speaks")
since = len(a.seen)
first = s.begin(a, talk, script([say("talking "), pause(2), say("end of talk")]))
until(lambda: a.said(since))
time.sleep(0.3)
second = s.begin(a, talk, "LATE WORDS")
s.same("both end by themselves", [a.end_of(turn)["result"]["stopReason"] for turn in (first, second)], ["end_turn"] * 2)
s.has("the model says all it had to", a.said(since), "talking end of talk")
s.has("and reads it then", str(s.model.talks()[-1]["contents"][-1]), "LATE WORDS")
s.end()
