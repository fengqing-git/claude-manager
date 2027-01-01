"""The person's hooks: a command that one refuses is not run, the model hears why, and the turn goes on.

Relied on by what keeps builds on the computer, and by what holds edits back in plan mode."""
import json

from bed.model import run, say, script
from bed.scene import CONFIG, HOME, OUT, Scene, read, write

HOOK = """import json, sys
said = json.load(sys.stdin)
with open(sys.argv[2], "a") as file: file.write(json.dumps([sys.argv[1], said]) + "\\n")
is_build = "cargo" in json.dumps(said.get("toolCall") or said)
refused = {"decision": "deny", "reason": "BED: build on the computer instead"}
print(json.dumps(refused if sys.argv[1] == "PreToolUse" and is_build and "echo fine" not in json.dumps(said.get("toolCall")) else {}))
"""
heard = f"{OUT}/hooks_heard.jsonl"
write(f"{HOME}/hook.py", HOOK)


def hook(event):
    return [{"type": "command", "command": f"python3 {HOME}/hook.py {event} {heard}", "timeout": 10}]


write(f"{CONFIG}/hooks.json", {"bed": {
    "PreToolUse": [{"matcher": "*", "hooks": hook("PreToolUse")}], "PostToolUse": [{"matcher": "*", "hooks": hook("PostToolUse")}],
    "PreInvocation": hook("PreInvocation"), "Stop": hook("Stop")}})
s = Scene("hooks")
a = s.app()
talk, _ = s.open(a)
since, end = s.say(a, talk, script([run("cargo build")], [run("echo fine")], [say("end")]))
s.has("the model hears why", s.model.outputs()[0], "denied by pre-tool hook", "build on the computer instead")
s.has("and goes on with something else", s.model.outputs()[1], "fine")
s.same("the person is only asked for that", [q["toolCall"]["title"] for q in a.questions(since)], ["echo fine"])
s.same("the turn ends by itself", (a.said(since).strip(), end["stopReason"]), ("end", "end_turn"))
told = [json.loads(line) for line in read(heard).splitlines()]
s.same("a hook hears of which conversation it is", {one["conversationId"] for _, one in told}, {talk})
s.same("each kind was run", {event for event, _ in told}, {"PreToolUse", "PostToolUse", "PreInvocation", "Stop"})
s.show("before a tool", next(one for event, one in told if event == "PreToolUse"), 1500)
s.end()
