"""A tool of ours that takes longer than the three minutes a server of `session/new` gets.

Relied on by `timeoutSeconds` in crates/cm-daemon/src/mcp/agy/spelling.rs."""
# slow
import time

from bed import plugin
from bed.model import call, say, script
from bed.scene import Scene

CHAT = plugin.CHATS[0]
s = Scene("ownslow")
plugin.install()
plugin.put()
a = s.app(env={"CM_AGY_CHAT": CHAT, "BED_SECONDS": "190"})
talk, _ = s.open(a)
plugin.tell_mode(CHAT, talk, "default")
began = time.monotonic()
since, end = s.say(a, talk, script([call("call_mcp_tool", ServerName="claude-manager_host", ToolName="slow", Arguments={"text": "x"})],
                                   [say("end")]), 260)
s.check("it takes that long", time.monotonic() - began > 185)
s.has("and the model hears what it said", s.model.outputs()[-1], '\\"x\\"', plugin.shown(CHAT))
s.same("the turn ends by itself", end and end["stopReason"], "end_turn")
s.end()
