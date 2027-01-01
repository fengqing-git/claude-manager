"""Our tool that starts a sub-session, as the app's plugin has it: nobody is asked by agy, in any mode, and the call is
told with all that was asked before the tool is run, which waits for the card that is drawn from it. A subagent's names
the conversation it works for.

Relied on by crates/cm-daemon/src/mcp/agy/spelling.rs and chat/sub_sessions/starts.rs."""
import json
import os

from bed import plugin, start_server
from bed.model import call, say, script
from bed.scene import CLI, OUT, Scene, read

CHAT = plugin.CHATS[0]
SERVER = "claude-manager_cm"
s = Scene("ownstart")
plugin.install()
plugin.put(["cm", "host"])


def start(title):
    return call("call_mcp_tool", ServerName=SERVER, ToolName="start_session", Arguments={"title": title, "prompt": "Find out why."})


def heard():
    asked = [json.loads(line) for line in read(f"{OUT}/heard-cm.jsonl").splitlines()]
    return [one["params"] for one in asked if one.get("method") == "tools/call"]


a = s.app(env={"CM_AGY_CHAT": CHAT, "BED_START_SECONDS": "2"})
talk, _ = s.open(a)
for mode in ("default", "accept-edits", "plan"):
    s.step(f"in the mode {mode}")
    s.check("agy takes it", "result" in a.ask("session/set_mode", {"sessionId": talk, "modeId": mode}))
    plugin.tell_mode(CHAT, talk, mode)
    since = s.begin(a, talk, script([start(f"Yes {mode}")], [say("done")]))
    title = f"Yes {mode}"
    s.becomes("the tool hears of it", lambda: [one["arguments"]["title"] for one in heard()][-1:], [title])
    told = [u["rawInput"] for u in a.updates("tool_call") + a.updates("tool_call_update") if title in json.dumps(u.get("rawInput"))]
    s.same("while it waits the call was told, with all that was asked", told[:1], [
        {"ServerName": SERVER, "ToolName": "start_session", "Arguments": {"title": title, "prompt": "Find out why."}}])
    s.same("the turn ends by itself", a.end_of(since, 30)["result"]["stopReason"], "end_turn")
    s.has("the model hears what came of it", s.model.outputs()[-1], start_server.OUTCOME)
s.same("nobody was asked", len(a.questions()), 0)
s.same("each names its conversation", {one["_meta"]["antigravity.google/conversation_id"] for one in heard()}, {talk})

s.step("a subagent's")
s.say(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=script([start("Mine")], [say("ok")]))], [say("done")]))
s.becomes("it is heard", lambda: [one["arguments"]["title"] for one in heard()][-1:], ["Mine"])
meta = heard()[-1]["_meta"]
s.check("as another conversation's", meta["antigravity.google/conversation_id"] != talk)
s.same("that works for this one", meta["antigravity.google/root_conversation_id"], talk)
s.end()
