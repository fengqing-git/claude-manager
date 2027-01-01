"""A long conversation opens again in a moment, and all of it comes before the answer does.

Relied on by the relay, which takes the answer for the end of the history."""
# alone: it measures
import time

from bed.model import is_for_a_title, say
from bed.scene import Scene

TURNS = 60
s = Scene("long", acts=lambda body: [say("Bed title" if is_for_a_title(body) else "word " * 400)])
a = s.app()
talk, _ = s.open(a)
for turn in range(TURNS):
    s.say(a, talk, f"turn {turn} " + "x" * 300)
a.close()

b = s.app("b")
began = time.monotonic()
since, answer = s.load(b, talk)
took = time.monotonic() - began
s.check("it opens in less than three seconds", took < 3)
s.show("it took", f"{took:.2f} s")
at = b.seen.index(answer)
before = [m["params"]["update"]["sessionUpdate"] for m in b.seen[since:at] if m.get("method") == "session/update"]
s.same("all of it is there by then", (before.count("user_message_chunk"), before.count("agent_message_chunk")), (TURNS, TURNS))
s.end()
