"""A tool that takes longer than the three minutes agy gives one, in several ways to ask for more."""
import time

from . import mcp_server
from .model import call, say, script
from .scene import CONFIG, OUT, Scene, write

LIMIT = 180


def tried(name, takes, way="", more=None, in_settings=False):
    s = Scene(name, settings={"permissions": {"allow": ["mcp(cm/*)"]}})
    server = mcp_server.named("cm", f"{OUT}/{name}_heard.jsonl", takes, way) | (more or {})
    if in_settings:
        ours = {"command": server["command"], "args": server["args"], "timeoutSeconds": 600}
        write(f"{CONFIG}/mcp_config.json", {"mcpServers": {"cm": ours}})
    a = s.app()
    talk, _ = s.open(a, mcp=[] if in_settings else [server])
    began = time.monotonic()
    turn = script([call("call_mcp_tool", ServerName="cm", ToolName="slow", Arguments={"text": "x"})], [say("end")])
    since, _ = s.say(a, talk, turn, takes + 40)
    took = time.monotonic() - began
    s.show("it took", f"{took:.1f} s")
    if in_settings:
        s.has("the model gets the answer", s.model.outputs()[0], "heard")
        s.check("after all the time it takes", took >= takes)
    else:
        s.has("the model hears that it was given up", s.model.outputs()[0], "timed out after 3m0s")
        s.check("after three minutes", LIMIT <= took < LIMIT + 10)
    s.same("nothing is told meanwhile", len(a.updates("tool_call_update", since)), 1)
    s.end()
