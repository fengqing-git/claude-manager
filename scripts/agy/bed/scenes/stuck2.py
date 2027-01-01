"""The model's very first answer is an error, with a second message waiting: that one is never answered, until the
person stops.

Relied on by the engine, which stops once and sends the message again."""
import time

from bed.model import fail, is_for_a_title, say, texts
from bed.scene import Scene


def acts(body):
    last = texts(body["contents"][-1]) if body.get("contents") else ""
    if is_for_a_title(body):
        return [say("t")]
    if "FIRST" in last and "SECOND" not in last:
        time.sleep(2)
        return [fail(400, "bad request of the bed", "INVALID_ARGUMENT")]
    return [say("answered")]


s = Scene("stuck2", acts=acts)
a = s.app()
talk, _ = s.open(a)
first = s.begin(a, talk, "FIRST")
time.sleep(1)
second = s.begin(a, talk, "SECOND")
s.check("the first ends", bool(a.end_of(first, 15)))
s.same("the second does not", a.end_of(second, 6), None)
a.tell("session/cancel", {"sessionId": talk})
s.same("to stop ends it", a.end_of(second, 5)["result"]["stopReason"], "cancelled")
since, end = s.say(a, talk, "THIRD")
s.same("the next one goes as any", (a.said(since).strip(), end["stopReason"]), ("answered", "end_turn"))
s.end()
