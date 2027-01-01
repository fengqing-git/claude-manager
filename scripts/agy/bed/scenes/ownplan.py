"""Plan mode with the app's hook: files and whatever is not known only to look stay as they are, a subagent's hands are
tied too, the model hears why, and the turn goes on. It stays so when the program behind the hook is gone.

Relied on by crates/cm-instance/src/builds/agy_guard.py and by what the app says of plan mode."""
import json
import os

from bed import ours, plugin
from bed.model import call, pause, run, say, script
from bed.scene import CLI, CONFIG, OUT, WORK, Scene, read, write

CHAT = plugin.CHATS[0]
s = Scene("ownplan")
plugin.install(place="linux")
plugin.put()
write(f"{CONFIG}/mcp_config.json", {"mcpServers": {"theirs": {"command": "/usr/bin/python3", "args": ["/bed/bed/mcp_server.py", f"{OUT}/theirs.jsonl"]}}})
a = s.app(env={"CM_AGY_CHAT": CHAT})
talk, _ = s.open(a)


def mode(name):
    plugin.tell_mode(CHAT, talk, name)
    s.check(f"the mode is {name}", "result" in a.ask("session/set_mode", {"sessionId": talk, "modeId": name}))


def turn(*steps, before=""):
    """What the model hears of each step, and how the turn ends."""
    already = len(s.model.outputs())
    since, end = s.say(a, talk, script(*[[step] for step in steps], [say("end")], before=before))
    return s.model.outputs()[already:], end["stopReason"], since


def write_file(path):
    return call("write_file", Path=path, Content="n")


def mine():
    return sorted(name for name in os.listdir(WORK) if not name.startswith("."))


s.step("while it plans")
mode("plan")
plan = f"{CLI}/brain/{talk}/implementation_plan.md"
heard, end, since = turn(write_file(f"{WORK}/a.txt"), run("echo b > b.txt"), run("ls -a"), write_file(plan),
                         call("call_mcp_tool", ServerName="claude-manager_host", ToolName="run", Arguments={"command": "touch x"}),
                         call("call_mcp_tool", ServerName="claude-manager_host", ToolName="echo", Arguments={"text": "x"}))
for what, answer in zip(("a file", "a command that writes", None, None, "a command on the computer", "what nobody knows of ours"), heard):
    if what:
        s.has(f"{what} is turned away, and why", answer, "this conversation is in plan mode")
s.has("a command that looks is run", heard[2], "..")
s.same("the plan is written down", read(plan), "n")
s.same("nothing else is", mine(), [])
s.same("and the turn ends by itself", end, "end_turn")

inner = script([write_file(f"{WORK}/c.txt")], [run("echo d > d.txt")], [run("cat /etc/hostname")], [say("child result")])
heard, end, since = turn(call("call_mcp_tool", ServerName="claude-manager_host", ToolName="run", Arguments={"command": "ls"}))
s.same("the person is asked about a command on the computer, though it only looks", len(a.questions(since)), 1)
heard, end, _ = turn(call("invoke_subagent", TypeName="self", Role="Helper", Prompt="x", Workspace="branch"))
s.has("a subagent gets no branch of its own", heard[0], "leave out `Workspace`")

already = len(s.model.outputs())
_, end = s.say(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=inner)], [say("waiting"), pause(1)], [say("done")]))
s.same("a subagent changes nothing either", (mine(), end["stopReason"]), ([], "end_turn"))
refused = [one for one in s.model.outputs()[already:] if "in plan mode" in one]
s.same("and hears why", len(refused), 2)
heard, end, _ = turn(call("run_workflow", Script="print(1)"), before="")
s.has("no workflow runs, which can change files unseen", heard[0], "in plan mode")

heard, end, since = turn(call("call_mcp_tool", ServerName="theirs", ToolName="echo", Arguments={"text": "x"}))
s.same("the person is asked about a server of their own, as always", len(a.questions(since)), 1)

s.step("without the program behind the hook")
program = f"{ours.LIBEXEC}/agy-guard.py"
os.rename(program, f"{program}.away")
heard, end, _ = turn(write_file(f"{WORK}/e.txt"))
s.same("it still changes nothing", (mine(), end), ([], "end_turn"))
s.has("and says what is wrong", heard[0], "the check of plan mode fails")
mode("default")
heard, _, _ = turn(write_file(f"{WORK}/f.txt"))
s.same("and outside plan mode all goes on", mine(), ["f.txt"])
os.rename(f"{program}.away", program)

s.step("switched off by the person, and on again, while the program runs")
mode("plan")
s.command("plugin", "disable", "claude-manager")
heard, _, _ = turn(write_file(f"{WORK}/m.txt"))
s.same("nothing turns a file away, which is why the app looks before each message", (mine(), plugin.look(WORK)), (["f.txt", "m.txt"], "off"))
os.unlink(f"{WORK}/m.txt")
s.command("plugin", "enable", "claude-manager")
heard, end, _ = turn(write_file(f"{WORK}/n.txt"), call("call_mcp_tool", ServerName="claude-manager_host", ToolName="echo", Arguments={"text": "x"}))
s.same("with the next message all is as it was", (mine(), plugin.look(WORK), end), (["f.txt"], "on", "end_turn"))
for what, answer in zip(("the file", "our tool, which it knows again,"), heard):
    s.has(f"{what} is turned away, and why", answer, "this conversation is in plan mode")

s.step("once the person agreed")
mode("accept-edits")
_, _, since = turn(call("call_mcp_tool", ServerName="claude-manager_host", ToolName="run", Arguments={"command": "ls"}))
s.same("nobody is asked about the computer any more", len(a.questions(since)), 0)
turn(write_file(f"{WORK}/g.txt"), run("echo h > h.txt"))
s.same("it does what it planned", mine(), ["f.txt", "g.txt", "h.txt"])
a.close()

s.step("with a goal, before which agy puts no /plan")
b = s.app("b", env={"CM_AGY_CHAT": plugin.CHATS[1]})
other, _ = s.open(b)
plugin.tell_mode(plugin.CHATS[1], other, "plan")
b.ask("session/set_mode", {"sessionId": other, "modeId": "plan"})
before = mine()
s.say(b, other, "/goal " + script([write_file(f"{WORK}/k.txt")], [run("echo l > l.txt")], [say("end")]))
s.same("it changes nothing either", mine(), before)
s.has("and hears why", s.model.outputs()[-1], "in plan mode")
b.close()

s.step("in a terminal, where nobody tells of modes")
c = s.app("c")
third, _ = s.open(c)
s.say(c, third, script([write_file(f"{WORK}/i.txt")], [say("end")], before="/plan "))
s.has("the word /plan does", s.model.outputs()[-1], "in plan mode")
s.say(c, third, script([write_file(f"{WORK}/j.txt")], [say("end")]))
s.same("and only for that turn", mine(), ["f.txt", "g.txt", "h.txt", "j.txt"])
s.end()
