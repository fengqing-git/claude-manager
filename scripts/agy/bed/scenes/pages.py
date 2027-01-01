"""The list of conversations comes whole, by folder if asked, and has none in which nothing was said.

Relied on by the list, which does not ask for more pages."""
from bed.model import is_for_a_title, say
from bed.scene import HOME, WORK, Scene

EACH = 20
s = Scene("pages", acts=lambda body: [say("Bed title" if is_for_a_title(body) else "ok")])
a = s.app()
for number in range(EACH):
    for folder in (WORK, HOME):
        s.say(a, s.open(a, cwd=folder)[0], f"chat {number}")
empty, _ = s.open(a)
answer = a.ask("session/list", {})["result"]
s.same("all of them", (len(answer["sessions"]), answer.get("nextCursor")), (2 * EACH, None))
s.check("but for the empty one", empty not in [one["sessionId"] for one in answer["sessions"]])
s.same("those of a folder", len(a.ask("session/list", {"cwd": WORK})["result"]["sessions"]), EACH)
s.end()
