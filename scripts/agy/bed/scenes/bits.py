"""Three small things: the list of what is to be done is a tool, two commands run at once, and a server of ours
gets another name where the person has one of the same.

Relied on by the engine's list of steps, and by the name our own server has."""
from bed import mcp_server
from bed.model import call, run, say, script
from bed.scene import CONFIG, OUT, Scene, write

s = Scene("bits")
a = s.app()
talk, _ = s.open(a)
steps = [{"title": f"Step {word}", "status": word} for word in ("done", "failed", "skipped", "in_progress", "pending")]
since, _ = s.say(a, talk, script(
    [call("update_steps", steps=steps)], [call("update_steps", steps=[{"title": "one", "status": "completed"}])], [say("ok")]))
shown = a.updates("tool_call", since)[0]
s.same("the list comes as a tool's arguments", (shown["name"], shown["rawInput"]["steps"]), ("update_steps", steps))
s.same("nobody is asked about it", a.questions(since), [])
s.has("these are the words for how far a step is", s.model.outputs()[-1], "'pending', 'in_progress', 'done', 'skipped', 'failed'")

s.step("loaded")
b = s.app("b")
since, _ = s.load(b, talk)
told = [(call["status"], call["rawInput"]["steps"]) for call in b.updates("tool_call", since)]
s.same("both calls are told again, and how they went", told, [
    ("completed", steps), ("failed", [{"title": "one", "status": "completed"}])])
b.close()

s.step("two commands at once")
since, _ = s.say(a, talk, script([run("echo A"), run("echo B")], [say("both")]))
s.same("each is asked for", sorted(q["toolCall"]["title"] for q in a.questions(since)), ["echo A", "echo B"])
s.same("the model gets both answers together", len(s.model.got()[-1]), 2)
a.close()

s.step("a server with a name the person has too")
write(f"{CONFIG}/mcp_config.json", {"mcpServers": {"cm": {"command": "/usr/bin/false"}}})
c = s.app("c")
other, _ = s.open(c, mcp=[mcp_server.named("cm", f"{OUT}/bits_heard.jsonl")])
since, _ = s.say(c, other, script([call("call_mcp_tool", ServerName="cm", ToolName="echo", Arguments={"text": "x"})], [say("ok")]))
s.check("ours cannot be called by it", "heard" not in "".join(s.model.outputs()[-1:]))
told = str(s.model.talks()[-1])
s.check("but by the same with something after it", "cm_" in told)
s.end()
