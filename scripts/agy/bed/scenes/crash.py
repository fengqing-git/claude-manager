"""agy is killed in the middle of a turn: what goes on without it, what is still there afterwards, and that two
programs with one conversation do not hear of each other.

Relied on by the relay, which ends the commands that are left and opens a conversation in one program only."""
import signal

from bed.model import run, say, script
from bed.scene import Scene, running, until

s = Scene("crash")
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("before")], before="Before it. "))
s.begin(a, talk, script([say("half "), run("sleep 60", 60000)], [say("never")], before="During it. "))
until(lambda: running("sleep 60"))
a.program.send_signal(signal.SIGKILL)
a.program.wait()
s.check("the command it started goes on", bool(running("sleep 60")))

s.step("in a new program")
b = s.app("b")
since, answer = s.load(b, talk)
s.check("the conversation opens", "result" in answer)
s.becomes("with what was said until then", lambda: (
    "before" in b.said(since), "Before it." in b.said(since, "user_message_chunk"),
    "During it." in b.said(since, "user_message_chunk")), (True, True, True))
_, end = s.say(b, talk, script([say("after it")]))
s.same("and goes on", end["stopReason"], "end_turn")

s.step("the same one in two programs")
c = s.app("c")
s.check("it opens a second time", "result" in s.load(c, talk)[1])
since = len(b.seen)
s.say(c, talk, script([say("spoken in c")]))
s.same("the first hears nothing of it", b.said(since), "")
s.say(b, talk, "What does b know?")
s.check("nor does its model", "spoken in c" not in str(s.model.talks()[-1]))
s.end()
