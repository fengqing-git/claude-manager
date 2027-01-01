"""The person refuses: the turn ends there and the model says no more, whatever was refused and however agy was
started.

Relied on by the engine, which sends a reason as the next message of the person."""
from bed import mcp_server
from bed.client import allow, refuse
from bed.model import call, run, say, script
from bed.scene import HOME, OUT, WORK, Scene, write

s = Scene("deny")
write(f"{HOME}/other/notes.txt", "theirs")
WHAT = {
    "a command": [run("echo hi")],
    "a file": [call("write_file", Path=f"{WORK}/a.txt", Content="x", Overwrite=True)],
    "a tool": [call("call_mcp_tool", ServerName="cm", ToolName="echo", Arguments={"text": "x"})],
    "a look outside": [call("read_file", Path=f"{HOME}/other/notes.txt")],
    "two commands": [run("echo A"), run("echo B")],
}


def withdrawn(message):
    return {"result": {"outcome": {"outcome": "cancelled"}}}


for name, args in (("one", ()), ("each", ("--process-per-session",))):
    s.step(f"agy acp {' '.join(args)}")
    a = s.app(name, args=args)
    talk, _ = s.open(a, mcp=[mcp_server.named("cm", f"{OUT}/deny_heard.jsonl")])
    for what, turn in [*WHAT.items(), ("an answer withdrawn", [run("echo hi")])]:
        a.answer = withdrawn if what == "an answer withdrawn" else refuse
        since, end = s.say(a, talk, script(turn, [say("I heard it")]))
        failed = a.updates("tool_call_update", since)[-1]["status"]
        s.same(f"{what}: the turn ends without a word", (end["stopReason"], a.said(since), failed), ("end_turn", "", "failed"))
        a.answer = allow
        since, _ = s.say(a, talk, script([say("next")]))
        s.same(f"{what}: the next one goes as any", a.said(since).strip(), "next")
s.end()
