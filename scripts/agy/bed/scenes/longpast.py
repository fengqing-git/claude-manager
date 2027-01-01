"""A long conversation: agy's own record of it stays one file with a time for each step, and all of it is told.

Relied on by looking at an old conversation (crates/cm-instance/src/agy/conversations.py)."""
import os
import time

from bed import ours
from bed.model import is_for_a_title, say
from bed.scene import CLI, WORK, Scene

TURNS = 60
LONG = "word " * 1600
s = Scene("longpast", acts=lambda body: [say("Bed title" if is_for_a_title(body) else LONG)])
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
for number in range(TURNS):
    s.say(a, talk, f"question {number}")
a.close()
logs = f"{CLI}/brain/{talk}/.system_generated/logs"
found = [os.path.join(folder, name) for folder, _, names in os.walk(logs) for name in names]
s.show("its record", {path.removeprefix(logs): os.path.getsize(path) for path in sorted(found)}, 1500)
parts = [path for path in found if "/chunks/transcript/" in path]
s.same("which it cuts up too, beside the whole", sum(map(os.path.getsize, parts)), os.path.getsize(f"{logs}/transcript.jsonl"))
s.check("in more than one part", len(parts) > 1)
listed = ours.ask("look")[0]
began = time.monotonic()
told = ours.ask("past", conversation=talk)
s.show("seconds to read it", round(time.monotonic() - began, 1))
updates = [one["params"]["update"] for one in told if one.get("method") == "session/update"]
asked = [one["content"]["text"] for one in updates if one["sessionUpdate"] == "user_message_chunk"]
s.same("every message of the person's is told", asked, [f"question {number}" for number in range(TURNS)])
answers = {}
for one in updates:
    if one["sessionUpdate"] == "agent_message_chunk":
        answers[one["messageId"]] = answers.get(one["messageId"], "") + one["content"]["text"]
s.same("and every answer, whole", (len(answers), {len(text.strip()) for text in answers.values()}), (TURNS, {len(LONG.strip())}))
steps = told[-2]["steps"]
s.same("each of the person's has a time", sum(is_persons for *_, is_persons in steps), TURNS)
timed = {step for step, *_ in steps}
s.same("and so has each answer", [name for name in answers if int(name.removeprefix("step-")) not in timed], [])
s.end()
