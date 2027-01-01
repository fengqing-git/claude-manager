"""What the person says is in agy's record of a conversation as something of its own kind, whoever it was said
to: at once where the model gets it, though the program is killed right behind. What a command in the background
does is there as another kind, though it changes the conversation's file. What no model got yet goes there with the
next message, from the next program too, and has the time it was said.

Relied on by the keeper of a conversation's program (`apps/desktop/guest/agy/spoken.py`), as it gives nothing to
one that does not know what was said in a terminal."""
import json
import os
import time

from bed.model import run, say, script
from bed.scene import CLI, CONFIG, HOME, WORK, Scene, read, write
from bed.terminal import ENTER, begin
from guest.agy.beside import Written

# A picture of one grey dot.
DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNoAAAAggCBd81ytgAAAABJRU5ErkJggg=="
HEAD, END = "<USER_REQUEST>\n", "\n</USER_REQUEST>"
s = Scene("spoken", settings={"trustedWorkspaces": [WORK]})
a = s.app()
talk, _ = s.open(a)
record = f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl"


def rows():
    return [json.loads(line) for line in read(record).splitlines()] if os.path.exists(record) else []


def spoken(since=0):
    return [row["content"].partition(END)[0].removeprefix(HEAD) for row in rows()[since:] if row["type"] == "USER_INPUT"]


for words in ("one", " two\n <b>&amp; 三 ", "/three"):
    since = len(rows())
    s.say(a, talk, words)
    s.same("a message is there word for word", spoken(since), [words])
s.say(a, talk, "long " * 3000)
s.check("of a long one the beginning", spoken()[-1].startswith("long " * 390))

s.step("in the mode for plans")
a.ask("session/set_mode", {"sessionId": talk, "modeId": "plan"})
picture = {"type": "image", "mimeType": "image/png", "data": DOT}
for words, wanted in (("one", "/plan one"), ("  two\n three ", "/plan two\n three"), ("/plan four", "/plan four"), ([picture], "/plan")):
    since = len(rows())
    s.say(a, talk, words)
    s.same("a word stands before it", spoken(since), [wanted])
a.ask("session/set_mode", {"sessionId": talk, "modeId": "default"})
s.same("the model's last word has no call in it", (rows()[-1]["type"], rows()[-1].get("tool_calls")), ("PLANNER_RESPONSE", None))

s.step("stopped in the same breath")
said = spoken()
turn = s.begin(a, talk, "not yet read")
a.tell("session/cancel", {"sessionId": talk})
s.same("the turn is over", a.end_of(turn)["result"]["stopReason"], "cancelled")
s.say(a, talk, "behind it")
s.same("it never goes there", spoken()[len(said):], ["behind it"])

s.step("a command in the background that prints")
since = len(rows())
s.begin(a, talk, script([run("while :; do echo x; sleep 0.2; done", wait=500)], [say("it runs")]))
s.becomes("the model is done", lambda: rows()[-1].get("content"), "it runs")
s.check("before that it had a call", any(row.get("tool_calls") for row in rows()[since:]))
time.sleep(1)
now = Written(talk)
time.sleep(4)
s.check("the file changes by itself", not now.is_as_it_was())
s.same("the record has nobody's words for that", len(spoken(since)), 1)

s.step("a terminal that is killed as soon as something is said there")
screen = begin("--conversation", talk, env=s.key)
screen.press("from a terminal")
os.write(screen.screen, ENTER.encode())
s.becomes("it is there", lambda: spoken()[-1], "from a terminal", 2)
os.kill(screen.pid, 9)
a.close()

s.step("said into a turn that ends before the model reads it")
b = s.app("b")
s.load(b, talk)
s.begin(b, talk, script([run("sleep 20", wait=19000)], [say("no")]))
s.becomes("a turn", lambda: bool(rows()[-1].get("tool_calls")), True)
s.begin(b, talk, "never read")
# Nothing tells that agy has it.
time.sleep(2)
b.close()
s.check("it is not there", "never read" not in spoken())
time.sleep(1.1)
loaded = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
c = s.app("c")
s.load(c, talk)
s.check("nor as it is opened again", "never read" not in spoken())
s.say(c, talk, "the next")
s.same("it goes there before the next message", spoken()[-2:], ["never read", "the next"])
said = [row["created_at"] for row in rows() if row["type"] == "USER_INPUT"][-2:]
s.same("with the time it was said", [one < loaded for one in said], [True, False])
c.close()

s.step("a hook of the person's own that says something")
added = {"injectSteps": [{"userMessage": "from a hook"}]}
write(f"{HOME}/hook.sh", f"test -e ~/said && echo '{{}}' && exit; touch ~/said; echo '{json.dumps(added)}'")
write(f"{CONFIG}/hooks.json", {"own": {"PreInvocation": [{"type": "command", "command": f"sh {HOME}/hook.sh", "timeout": 10}]}})
d = s.app("d")
s.load(d, talk)
said, (since, _) = spoken(), s.say(d, talk, "with a hook")
s.same("it is there as a person's words", spoken()[len(said):], ["with a hook", "from a hook"])
s.same("and said to the app, as none of the app's own is", d.said(since, "user_message_chunk"), "from a hook")
s.end()
