"""A conversation in a new program: the list, the history that is played again, a copy, and what there is no
method for.

Relied on by the relay when a conversation is taken up again, and by the list of conversations."""
from bed.model import run, say, script, texts
from bed.scene import WORK, Scene, short

s = Scene("again")
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("answer one")], before="First words. "))
s.say(a, talk, script([run("echo tool")], [say("answer two")], before="Second words. "))
a.close()

s.step("in a new program")
b = s.app("b")
listed = b.ask("session/list", {})["result"]["sessions"]
s.same("it is listed with its title and folder", [(o["sessionId"], o["cwd"], o["title"]) for o in listed],
       [(talk, WORK, "Bed title")])
s.same("another folder has none", b.ask("session/list", {"cwd": "/tmp"})["result"]["sessions"], [])
since, _ = s.load(b, talk)
s.becomes("all of it is played again, in order", lambda: [
    u["sessionUpdate"] for u in b.updates(None, since)
    if u["sessionUpdate"] in ("user_message_chunk", "agent_message_chunk", "tool_call")],
    ["user_message_chunk", "agent_message_chunk", "user_message_chunk", "tool_call", "agent_message_chunk"])
s.check("what the person said has no number", all("messageId" not in u for u in b.updates("user_message_chunk", since)))

s.step("a copy")
copy = b.ask("session/fork", {"sessionId": talk, "cwd": WORK, "mcpServers": []})["result"]["sessionId"]
s.check("is another conversation", copy != talk)
s.say(b, copy, "What was said?")
s.has("that knows all of the first", texts(s.model.talks()[-1]["contents"][0]), "First words")

s.step("without playing it again")
c = s.app("c")
since, answer = s.load(c, talk, method="session/resume")
s.check("it opens", "result" in answer)
s.same("nothing is played", c.updates("user_message_chunk", since) + c.updates("agent_message_chunk", since), [])
_, end = s.say(c, talk, script([say("answer three")]))
s.same("and goes on", end["stopReason"], "end_turn")
s.same("it can be let go", c.ask("session/close", {"sessionId": talk})["result"], {})

s.step("what there is not")
gone = "00000000-0000-4000-8000-000000000000"
s.same("a conversation that is gone has an error of its own", s.load(c, gone)[1]["error"]["code"], -32002)
for method in ("session/delete", "session/set_title", "session/rename", "session/rewind"):
    s.same(f"there is no {method}", c.ask(method, {"sessionId": talk})["error"]["code"], -32601)
s.show("a list", short(listed))
s.end()
