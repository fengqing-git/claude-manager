"""Going back in a terminal and leaving without a word: agy's record stays as it was, though the conversation ends
earlier. Its files tell of it, and are else left alone but for once, half a minute after the last turn.

Relied on by what is kept of an old conversation (crates/cm-instance/src/agy/conversations.py)."""
# slow: agy lets go of its files after half a minute
import time

from bed import ours
from bed.model import say, script
from bed.scene import CLI, WORK, Scene, read
from bed.terminal import ENTER, begin

UP = "\x1b[A"
s = Scene("silentback", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
for words in ("One", "Two", "Three", "Four"):
    s.say(a, talk, script([say(f"answer {words}")], before=f"{words} words. "))


def past(**known):
    lines = ours.ask("past", conversation=talk, **known)
    updates = [one["params"]["update"] for one in lines if one.get("method") == "session/update"]
    return ([one["content"]["text"] for one in updates if one["sessionUpdate"] == "agent_message_chunk"], lines[-2])


time.sleep(36)
everything = [f"answer {words}" for words in ("One", "Two", "Three", "Four")]
told, last = past()
s.same("all of it is told while it is idle", told, everything)
known = last["stamp"]
a.close()
s.same("the app's leaving is nothing new", past(stamp=known)[1], {"stamp": known, "isSame": True})
screen = begin("--conversation", talk, env=s.key)
s.check("it was only opened in a terminal", screen.close())
s.same("nor is that", past(stamp=known)[1], {"stamp": known, "isSame": True})
before = read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl")
screen = begin("--conversation", talk, env=s.key)
screen.press("/rewind")
screen.shows("previous message")
at = screen.press(ENTER)
screen.shows("(current)", at)
for _ in range(2):
    screen.press(UP)
screen.press(ENTER)
screen.look(2)
s.check("it is left", screen.close())
s.same("agy's record says nothing of it", read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl"), before)
s.same("it is told as it is now", past(stamp=known)[0], everything[:2])
s.end()
