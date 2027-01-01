"""The names of servers that agy gives tools to: letters, digits, `_` and `-`. One with anything else in its name is
there, and its tools are not.

Relied on by `server_name` in crates/cm-instance/src/agy/plugin.rs."""
from bed import plugin
from bed.model import call, say, script
from bed.scene import Scene

WORKS = ("host", "A-1_c", "x" * 32)
FAILS = ("a.b", "a b", "\u7b14\u8bb0", "a/b", "a:b", "a@b", "x" * 80)
s = Scene("servernames")
plugin.install()
plugin.put([*WORKS, *FAILS])
a = s.app(env={"CM_AGY_CHAT": plugin.CHATS[0]})
talk, _ = s.open(a)
plugin.tell_mode(plugin.CHATS[0], talk, "default")
for name in (*WORKS, *FAILS):
    s.say(a, talk, script([call("call_mcp_tool", ServerName=f"claude-manager_{name}", ToolName="echo", Arguments={"text": "x"})], [say("end")]))
    s.same(f"{name[:40]}: has tools", " env " in s.model.outputs()[-1], name in WORKS)
s.end()
