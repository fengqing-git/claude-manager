"""Two conversations of the app's at once: each program starts servers of its own that show whose they are, and each
call names its conversation, a subagent's the one it works for as well. agy keeps what it knows of a server's tools for
the whole account, so a server that is not for a conversation has to refuse: then the others keep theirs.

Relied on by crates/cm-daemon/src/mcp/agy and mcp/codex/conversations.rs."""
import json
import os

from bed import plugin
from bed.model import call, pause, say, script
from bed.scene import CLI, OUT, Scene, read

s = Scene("owntwo")
plugin.install()
plugin.put(["host", "task"])


def tool(server, text):
    return call("call_mcp_tool", ServerName=f"claude-manager_{server}", ToolName="echo", Arguments={"text": text})


def tools_of(server):
    folder = f"{CLI}/mcp/claude-manager_{server}"
    return sorted(name for name in os.listdir(folder) if name.endswith(".json")) if os.path.isdir(folder) else []


talks = {}
clients = {}
for name, chat, refuses in (("a", plugin.CHATS[0], ""), ("b", plugin.CHATS[1], "builtin:task")):
    clients[name] = s.app(name, env={"CM_AGY_CHAT": chat, "BED_REFUSES": refuses})
    talks[name], _ = s.open(clients[name])
    plugin.tell_mode(chat, talks[name], "default")
turns = {name: s.begin(clients[name], talks[name], script([tool("host", f"TALK-{name}")], [pause(1), tool("host", f"AGAIN-{name}")], [say("end")]))
         for name in clients}
s.same("both turns end", [clients[name].end_of(turns[name], 40)["result"]["stopReason"] for name in clients], ["end_turn"] * 2)
heard = " ".join(s.model.outputs())
for name, chat in zip("ab", plugin.CHATS):
    s.has(f"{name}'s server knows it is {name}'s", heard, f'TALK-{name}\\"}} env {plugin.shown(chat)}')
calls = [json.loads(line)["params"] for line in read(f"{OUT}/heard-host.jsonl").splitlines() if '"tools/call"' in line]
whose = {(one["arguments"]["text"][-1], one["_meta"]["antigravity.google/conversation_id"]) for one in calls}
s.same("and each call says which conversation makes it", whose, set(talks.items()))

s.step("a server that refuses one of them")
s.same("the other one's tools are still described", tools_of("task"), ["echo.json", "slow.json"])
told = {name: next(text for text in map(json.dumps, s.model.talks()) if f"TALK-{name}" in text) for name in clients}
s.same("agy tells of it only the one that it is for", {name: "claude-manager_task" in text for name, text in told.items()}, {"a": True, "b": False})
at = told["b"].find("claude-manager_task")
s.show("where", told["b"][max(0, at - 500):at + 300] if at >= 0 else "nowhere", 900)
since, _ = s.say(clients["b"], talks["b"], script([tool("task", "x")], [say("end")]))
s.has("which does not get at it", s.model.outputs()[-1], "these tools are not open to this conversation")
s.say(clients["a"], talks["a"], script([tool("task", "still")], [say("end")]))
s.has("the other one does", s.model.outputs()[-1], "still")

s.step("a subagent")
since, _ = s.say(clients["a"], talks["a"], script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=script([tool("task", "child")], [say("ok")]))],
                                                  [say("waiting"), pause(1)], [say("done")]))
calls = [json.loads(line)["params"] for line in read(f"{OUT}/heard-task.jsonl").splitlines() if '"tools/call"' in line]
meta = next(one["_meta"] for one in calls if one["arguments"]["text"] == "child")
s.check("is another conversation", meta["antigravity.google/conversation_id"] != talks["a"])
s.same("that names the one it works for", meta["antigravity.google/root_conversation_id"], talks["a"])
s.end()
