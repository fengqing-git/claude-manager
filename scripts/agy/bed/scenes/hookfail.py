"""Every way a hook can fail: agy runs the tool as if nobody had been asked. Only one JSON object as the whole output
of a program that ends with 0 counts.

Relied on by crates/cm-instance/src/builds/agy-guard, which answers when the program behind it cannot."""
from bed.model import run, say, script
from bed.scene import CONFIG, Scene, write

DENY = """echo '{"decision":"deny","reason":"BED says no"}'"""
CASES = {
    "it fails": ("exit 1", False),
    "it says no and fails": (f"{DENY}; exit 1", False),
    "it says nothing": ("true", False),
    "it says something else": ("echo '{ nope'", False),
    "it says something before": (f"echo hello; {DENY}", False),
    "it takes too long": (f"sleep 5; {DENY}", False),
    "it is not there": ("/nowhere/x", False),
    "it says no": (DENY, True),
    "it says no, and something to nobody": (f"echo words >&2; {DENY}", True),
    "somebody says no for it": (f"/nowhere/x || {DENY}", True),
}
s = Scene("hookfail")
for title, (command, holds) in CASES.items():
    write(f"{CONFIG}/hooks.json", {"bed": {"PreToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": command, "timeout": 2}]}]}})
    a = s.app(title.replace(" ", "_").replace(",", ""))
    talk, _ = s.open(a)
    s.say(a, talk, script([run("echo RAN")], [say("end")]))
    s.same(f"{title}: the command is {'held back' if holds else 'run'}", "BED says no" in s.model.outputs()[-1], holds)
    a.close()
s.end()
