"""Two conversations in one program are at work at the same time; with a program for each it takes twice as much.

Relied on by the limit on how many conversations of an account are at work."""
# alone: it measures
import subprocess
import time

from bed import mcp_server
from bed.model import pause, say, script
from bed.scene import OUT, Scene


def programs():
    """How many megabytes each `agy` has."""
    lines = subprocess.run(["ps", "-eo", "rss,comm"], capture_output=True, text=True).stdout.splitlines()
    return [int(line.split()[0]) // 1024 for line in lines if line.split()[1:] == ["agy"]]


s = Scene("many")
found = {}
for name, args in (("one", ()), ("each", ("--process-per-session",))):
    a = s.app(name, args=args)
    server = mcp_server.named("cm", f"{OUT}/many_heard.jsonl")
    talks = [s.open(a, mcp=[server])[0] for _ in range(2)]
    began = time.monotonic()
    turns = [s.begin(a, talk, script([say("x"), pause(2), say("y")])) for talk in talks]
    for turn in turns:
        a.end_of(turn)
    s.check(f"{name}: both are at work at once", time.monotonic() - began < 3.5)
    found[name] = programs()
    a.close()
s.same("programs: one for all, or one more than there are conversations", [len(found["one"]), len(found["each"])], [1, 3])
s.show("megabytes", found)
s.end()
