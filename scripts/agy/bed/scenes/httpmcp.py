"""Servers of tools over HTTP: the header we give comes with each request, and so does the conversation it is for.

Relied on by our own server of tools, which tells conversations apart by it."""
from bed import mcp_server
from bed.mcp_web import Web
from bed.model import call, say, script
from bed.scene import OUT, Scene

s = Scene("httpmcp", settings={"permissions": {"allow": ["mcp(web/*)", "mcp(cm/*)"]}})
web = Web()
server = {"type": "http", "name": "web", "url": web.url, "headers": [{"name": "Authorization", "value": "Bearer bed"}]}
a = s.app()
talk, _ = s.open(a, mcp=[server, mcp_server.named("cm", f"{OUT}/httpmcp_heard.jsonl")],
                 _meta={"antigravity": {"eagerMcpServers": ["cm"]}})
since, _ = s.say(a, talk, script([call("call_mcp_tool", ServerName="web", ToolName="echo", Arguments={"text": "x"})], [say("end")]))
s.same("the model gets what the tool said", "web heard" in s.model.outputs()[0], True)
s.same("nobody is asked where the settings allow it", a.questions(since), [])
s.same("every request has our header", {one["auth"] for one in web.heard}, {"Bearer bed"})
called = next(one["message"]["params"] for one in web.heard if one["message"]["method"] == "tools/call")
s.same("a call says for which conversation it is", called["_meta"]["antigravity.google/conversation_id"], talk)
offered = {tool["name"] for body in s.model.talks() for group in body.get("tools", []) for tool in group["functionDeclarations"]}
s.same("a server's tools can stand among the model's own", {name for name in offered if "mcp" in name},
       {"call_mcp_tool", "mcp_cm_echo", "mcp_cm_slow"})
s.end()
