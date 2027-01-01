"""A server of tools that we bring along: it gets its environment, its tools are asked for unless the settings allow
them, and it lives as long as the program.

Relied on by our own server and by what a crew's member is given."""
from bed import mcp_server
from bed.model import call, say, script
from bed.scene import CLI, OUT, Scene, read, running

s = Scene("mcp", settings={"permissions": {"allow": ["mcp(cm/echo)"]}})
a = s.app()
heard = f"{OUT}/mcp_heard.jsonl"
talk, _ = s.open(a, mcp=[mcp_server.named("cm", heard, 1, token="token-of-this-chat")])


def tool(name, text):
    return call("call_mcp_tool", ServerName="cm", ToolName=name, Arguments={"text": text})


since, end = s.say(a, talk, script([tool("echo", "x")], [tool("slow", "y")], [say("used")]))
s.has("the model gets what each said, with our environment", " ".join(s.model.outputs()), 'x', 'y', "env token-of-this-chat")
s.same("only the one that is not allowed is asked for", len(a.questions(since)), 1)
s.show("which looks so", a.questions(since)[0]["toolCall"], 900)
told = str(s.model.talks()[0])
s.check("what the server says of itself is not told to the model", "Bed instructions." not in told)
s.same("it is in a file the model can read", read(f"{CLI}/mcp/cm/instructions.md").strip(), "Bed instructions.")
s.show("where the model is told of it", told[max(0, told.find("instructions.md") - 700):][:900], 900)
s.has("the server hears for which conversation a call is", read(heard), f'"antigravity.google/conversation_id":"{talk}"')
s.same("the turn ends by itself", end["stopReason"], "end_turn")
a.ask("session/close", {"sessionId": talk})
s.check("it stays when the conversation is let go", bool(running("mcp_server.py")))
a.close()
s.becomes("and ends with agy", lambda: running("mcp_server.py"), [], 5)
s.end()
