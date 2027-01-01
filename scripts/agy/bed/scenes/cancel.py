"""The person stops: while the model speaks, while a command runs, and while agy waits for an answer.

Relied on by the engine's stop, and by the relay, which leaves the command to agy then."""
import time

from bed.client import allow
from bed.model import pause, run, say, script
from bed.scene import Scene, running

s = Scene("cancel")
a = s.app()
talk, _ = s.open(a)


def stopped(where, words, after):
    turn = s.begin(a, talk, words)
    time.sleep(after)
    began = time.monotonic()
    a.tell("session/cancel", {"sessionId": talk})
    answer = a.end_of(turn, 10)
    s.same(f"{where}: the turn says it was stopped", answer and answer["result"]["stopReason"], "cancelled")
    s.check(f"{where}: at once", time.monotonic() - began < 2)


stopped("while it speaks", script([say("one "), pause(1), say("two "), pause(8), say("three")]), 1.5)
stopped("while a command runs", script([run("sleep 777", 60000)], [say("never")]), 2)
s.becomes("the command is gone", lambda: running("sleep 777"), [], 5)
a.answer = lambda message: None
stopped("while it asks", script([run("touch asked")], [say("never")]), 2)
a.answer = allow
_, end = s.say(a, talk, script([say("still here")]))
s.same("the next turn goes as any", end["stopReason"], "end_turn")
s.tell(a)
s.end()
