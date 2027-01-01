"""What only a project brings goes to its conversation with `session/new`, started by the program of ours that starts the
plugin's servers too: it says whose it is and where it works alike. One of a name in the person's own settings is theirs.

Relied on by crates/cm-daemon/src/mcp/agy/opening.rs."""
from bed import ours, plugin
from bed.model import call, say, script
from bed.scene import CONFIG, OUT, Scene, write

CHAT = plugin.CHATS[0]
s = Scene("ownfolder")
plugin.install()
plugin.put(["host"])
write(f"{CONFIG}/mcp_config.json", {"mcpServers": {"taken": {"command": "/usr/bin/python3",
                                                              "args": ["/bed/bed/mcp_server.py", f"{OUT}/theirs.jsonl"]}}})


def of_project(name):
    return {"name": name, "command": f"{ours.LIBEXEC}/agy-mcp", "args": [f"project:{name}"],
            "env": [{"name": "CM_AGY_CHAT", "value": CHAT}]}


def tool(server):
    return [call("call_mcp_tool", ServerName=server, ToolName="echo", Arguments={"text": server})]


a = s.app(env={"CM_AGY_CHAT": CHAT})
talk, _ = s.open(a, mcp=[of_project("notes"), of_project("taken")])
plugin.tell_mode(CHAT, talk, "default")
since, _ = s.say(a, talk, script(tool("notes"), tool("claude-manager_host"), tool("taken"), [say("end")]))
notes, host, taken = s.model.outputs()[-3:]
s.has("the project's server knows whose it is and where it works", notes, f"env {plugin.shown(CHAT)} in /home/lab/work")
s.has("so do ours", host, f"env {plugin.shown(CHAT)} in /home/lab/work")
s.has("one of a name in the person's settings is theirs", taken, "env none")
s.same("the person is asked about both that are not ours",
       [q["toolCall"]["rawInput"]["ServerName"] for q in a.questions(since)], ["notes", "taken"])
s.end()
