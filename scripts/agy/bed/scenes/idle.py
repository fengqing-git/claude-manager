"""A command that is left in the background ends: agy wakes the model by itself, all within the same turn.

Relied on by the engine: whoever waits for the end of the turn waits for that as well."""
import json

from bed.model import run, say, script
from bed.scene import CONFIG, HOME, OUT, Scene, read, write

heard = f"{OUT}/idle_heard.jsonl"
write(f"{HOME}/hook.py", """import json, sys
said = json.load(sys.stdin)
with open(sys.argv[1], "a") as file: file.write(json.dumps(said) + "\\n")
print("{}")
""")
write(f"{CONFIG}/hooks.json", {"bed": {"Stop": [{"type": "command", "command": f"python3 {HOME}/hook.py {heard}", "timeout": 10}]}})
s = Scene("idle")
a = s.app()
talk, _ = s.open(a)
since, end = s.say(a, talk, script([run("sleep 3; echo woke", 300)], [say("left it")]))
s.same("the model speaks when it leaves it and when it is over", a.said(since).split(), ["left", "it"] * 2)
s.same("the turn ends once", end["stopReason"], "end_turn")
stops = [json.loads(line) for line in read(heard).splitlines()]
s.same("a hook hears whether something still goes on", [one["fullyIdle"] for one in stops], [False, True])
s.end()
