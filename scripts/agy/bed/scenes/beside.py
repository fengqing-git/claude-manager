"""One conversation in two programs at once: neither hears of what the other says, and the one that speaks
last writes over the other's, step by step: what is left of that stands behind an answer it has nothing to
do with. The conversation's file tells, as agy writes nothing between turns.

Relied on by the keeper of a conversation's program (`apps/desktop/guest/agy/beside.py`, which looks here
too), as it gives nothing to one whose file somebody else wrote in; and by the app, which never opens a
second one."""
# slow: agy closes the file after half a minute
import os
import time

from bed.model import run, say, script
from bed.scene import CLI, Scene
from guest.agy.beside import Written

s = Scene("beside")


def goes_on(words):
    _, said = s.command("-p", script([say(words)]), "--conversation", talk)
    s.has("another program goes on with it", said, words)


def asked(client, since):
    return [one["content"]["text"] for one in client.updates("user_message_chunk", since)]


a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([run("echo hi")], [say("one")]))
time.sleep(1)
now = Written(talk)
log = f"{CLI}/conversations/{talk}.db-wal"
s.check("what was said is in the log beside the file", os.path.getsize(log) > 0)
time.sleep(35)
s.check("it is in the file after half a minute, and the log gone", not os.path.exists(log))
s.check("that is no change", now.is_as_it_was())
goes_on("said elsewhere")
s.check("what another one says is", not now.is_as_it_was())

s.step("what comes of it")
b = s.app("b")
since, _ = s.load(b, talk)
s.has("one that opens it now knows both", b.said(since), "one", "said elsewhere")
s.same("and what was asked", len(asked(b, since)), 2)
s.say(a, talk, script([say("two")]))
c = s.app("c")
since, _ = s.load(c, talk)
s.has("the first goes on", c.said(since), "one", "two")
s.same("where the other had asked, it asked", ["elsewhere" in one for one in asked(c, since)], [False, False])
s.end()
