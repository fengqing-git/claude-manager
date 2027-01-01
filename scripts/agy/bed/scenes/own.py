"""The app's own plugin, as the app writes it: its tools have its name before theirs and go without asking in the
app's conversations alone, its rule is told, its hook sends builds away, and what the person has is as it was. They can
turn it off, and a project can leave it out, which the app's program sees.

Relied on by crates/cm-instance/src/agy/plugin.rs and crates/cm-daemon/src/mcp/agy."""
import json
import os
import shutil

from bed import mcp_server, plugin
from bed.model import call, run, say, script
from bed.scene import CONFIG, HOME, OUT, WORK, Scene, read, write

CHAT = plugin.CHATS[0]
s = Scene("own")
plugin.install()
theirs = mcp_server.named("host", f"{OUT}/theirs.jsonl")
mine = {f"{CONFIG}/mcp_config.json": json.dumps({"mcpServers": {"host": {name: theirs[name] for name in ("command", "args")}}}),
        f"{CONFIG}/hooks.json": "{ not json", f"{HOME}/.gemini/GEMINI.md": "MY-OWN-RULE\n"}
for path, text in mine.items():
    write(path, text)
s.same("the app writes it", plugin.put(), (0, "written"))
s.same("and only once", plugin.put(), (0, "same"))


def echo(server, text):
    return call("call_mcp_tool", ServerName=server, ToolName="echo", Arguments={"text": text})


def ours(client, talk):
    """What the model hears of our tool."""
    already = len(s.model.outputs())
    s.say(client, talk, script([echo("claude-manager_host", "x")], [say("end")]))
    return " ".join(s.model.outputs()[already:])


def asked(client, since):
    """What the person is asked about: a server of tools, or a command."""
    return [q["toolCall"]["rawInput"].get("ServerName") or q["toolCall"]["title"] for q in client.questions(since)]


s.step("in a conversation of the app's")
a = s.app(env={"CM_AGY_CHAT": CHAT})
talk, _ = s.open(a)
plugin.tell_mode(CHAT, talk, "default")
since, end = s.say(a, talk, script([echo("claude-manager_host", "x")], [echo("host", "y")], [run("cargo build")], [run("echo fine")], [say("end")]))
heard = s.model.outputs()
s.has("our tool knows whose it is, and where the conversation works", heard[0], '\\"x\\"', f"{plugin.shown(CHAT)} in {WORK}")
s.has("theirs of the same name is another one", heard[1], '\\"y\\"', "env none")
s.has("a build goes to the computer", heard[2], "denied by pre-tool hook", "claude-manager_host", "job_start")
s.same("they are asked about their own alone, and what is no build", asked(a, since), ["host", "echo fine"])
s.same("the turn ends by itself", end["stopReason"], "end_turn")
told = json.dumps(s.model.talks()[0], ensure_ascii=False)
s.has("agy is told of this Linux, and what the person tells it", told, "Claude Manager's tools are the MCP servers", "MY-OWN-RULE")
called = [json.loads(line) for line in read(f"{OUT}/heard-host.jsonl").splitlines() if '"tools/call"' in line]
s.same("each call names its conversation", [one["params"]["_meta"]["antigravity.google/conversation_id"] for one in called], [talk])
a.close()

s.step("in a terminal, or an agy that a command starts")
b = s.app("b", env={"CM_AGY_CHAT": CHAT})
other, _ = s.open(b)
since, _ = s.say(b, other, script([echo("claude-manager_host", "x")], [run("cargo build")], [say("end")]))
s.same("they are asked about ours", asked(b, since), ["claude-manager_host"])
s.has("and builds are sent away all the same", s.model.outputs()[-1], "claude-manager_host")
b.close()

s.step("it can be turned off")
s.same("it is on", plugin.look(WORK), "on")
s.same("by the person", s.command("plugin", "disable", "claude-manager")[0], 0)
s.same("which is seen", plugin.look(WORK), "off")
c = s.app("c")
talk, _ = s.open(c)
s.has("its tools are gone", ours(c, talk), "echo is not enabled for server claude-manager_host")
c.close()
s.same("writing it leaves it off", (plugin.put(place="linux"), plugin.look(WORK)), ((0, "written"), "off"))
s.same("until they turn it on", (s.command("plugin", "enable", "claude-manager")[0], plugin.look(WORK)), (0, "on"))
below = f"{WORK}/web/src"
os.makedirs(below)
for title, name, text in (
        ("leaves it out", "plugins.json", {"entries": [], "exclude": ["claude-manager"]}),
        ("has one of that name", "plugins/claude-manager/plugin.json", {"name": "claude-manager", "version": "1", "description": "x"})):
    write(f"{WORK}/.agents/{name}", text)
    d = s.app(title.replace(" ", "_"))
    talk, _ = s.open(d, cwd=below)
    s.has(f"a project above {title}: no tools", ours(d, talk), "echo is not enabled for server claude-manager_host")
    s.same("which is seen", plugin.look(below), "hidden")
    d.close()
    shutil.rmtree(f"{WORK}/.agents")
write(f"{WORK}/.agents/hooks.json", {"claude-manager": {"enabled": False}})
e = s.app("e")
talk, _ = s.open(e)
s.say(e, talk, script([run("cargo --version")], [run("cargo build")], [say("end")]))
s.check("a project above turns our hook off: no build is sent away", "claude-manager_host" not in s.model.outputs()[-1])
s.same("which is seen", plugin.look(WORK), "hidden")
s.same("what the person has is to the letter as it was", {path: read(path) for path in mine}, mine)
s.end()
