"""Going back in a terminal: agy's record goes on behind what was taken back, with the same numbers once more, and we
read it as it stands.

Relied on by the times in an old conversation and by rewinding (crates/cm-instance/src/agy/conversations.py)."""
import json
import time

from bed import ours
from bed.model import say, script
from bed.scene import CLI, WORK, Scene, read
from bed.terminal import ENTER, begin, type_in

UP = "\x1b[A"
s = Scene("takenback", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
for words in ("One", "Two", "Three", "Four"):
    s.say(a, talk, script([say(f"answer {words}")], before=f"{words} words. "))
a.close()


def told(name):
    updates = [one["params"]["update"] for one in ours.ask("past", conversation=name) if one.get("method") == "session/update"]
    return [one["content"]["text"] for one in updates if one["sessionUpdate"] == "agent_message_chunk"]


def go_back(screen, messages):
    """Before the last so many messages; the words of the first of them are sent once more."""
    screen.press("/rewind")
    screen.shows("previous message")
    at = screen.press(ENTER)
    screen.shows("(current)", at)
    for _ in range(messages):
        screen.press(UP)
    screen.press(ENTER)
    screen.look(2)
    at = screen.press(ENTER)
    return at


seen_by = int(time.time())
screen = begin("--conversation", talk, env=s.key)
at = go_back(screen, 2)
s.check("it goes on from there", screen.shows("answer Three", at))
s.check("and further", type_in(screen, "New words", "answer Three"))
s.check("it is left", screen.close())
rows = [json.loads(line) for line in read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl").splitlines()]
numbers = [row["step_index"] for row in rows]
s.show("agy's record", numbers)
s.check("numbers are there twice", numbers.count(4) == 2 and numbers[:8] == list(range(8)))
steps = ours.ask("past", conversation=talk)[-2]["steps"]
s.same("we have each once", [number for number, *_ in steps], list(range(max(numbers) + 1)))
persons = [number for number, _, is_persons in steps if is_persons]
s.show("the person's", persons)
s.same("four messages, and the first two where they were", (len(persons), persons[:3]), (4, [0, 2, 4]))
s.same("back to the third", told(ours.ask("fork", conversation=talk, step=3, cwd=WORK)[0]["fork"]), ["answer One", "answer Two"])
s.same("not to a step that another one has the number of by now",
       ours.ask("fork", conversation=talk, step=5, cwd=WORK, by=seen_by, now=int(time.time()))[-1]["problem"], "changed")
s.check("but to one from before that",
        "fork" in ours.ask("fork", conversation=talk, step=3, cwd=WORK, by=seen_by, now=int(time.time()))[0])
s.end()
