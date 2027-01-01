"""The first words: what agy says it can do, a conversation, an answer piece by piece, its title and what was used.

Relied on by the engine throughout."""
from bed.model import pause, say, script, think
from bed.scene import Scene, option_of

s = Scene("hello")
a = s.app()
hello = a.hello["result"]
s.same("it speaks this protocol", hello["protocolVersion"], 1)
s.same("it says which release it is", hello["agentInfo"], {"name": "Antigravity ACP Server", "version": s.command("--version")[1].strip()})
can = hello["agentCapabilities"]
s.check("it opens conversations again", can["loadSession"])
s.same("and lists, copies and closes them", {"resume", "close", "load", "list", "fork"} - set(can["sessionCapabilities"]), set())
s.check("it takes pictures and servers of tools over HTTP", can["promptCapabilities"]["image"] and can["mcpCapabilities"]["http"])
s.same("ways to sign in", [way["id"] for way in hello["authMethods"]][:2], ["oauth-personal", "gemini-api-key"])

talk, opened = s.open(a)
s.same("there are three modes", option_of(opened, "mode"), ["default", "accept-edits", "plan"])
s.check("models, each with how hard it thinks", bool(option_of(opened, "model")) and "low" in option_of(opened, "thought_level"))
since, end = s.say(a, talk, script([think("hm"), say("Hel"), pause(0.3), say("lo from the bed.")]))
s.same("the answer comes in pieces", [u["content"]["text"] for u in a.updates("agent_message_chunk", since)], ["Hel", "lo from the bed."])
s.same("so does what it thinks", a.said(since, "agent_thought_chunk"), "hm")
s.same("the turn says what it used", (end["stopReason"], end["usage"]["totalTokens"]), ("end_turn", 110))
s.becomes("the title comes on its own", lambda: [u["title"] for u in a.updates("session_info_update", since)], ["Bed title"])
usage = a.updates("usage_update", since)[-1]
s.same("how full it is comes too", (usage["used"], usage["size"]), (110, 1048576))
commands = [c["name"] for u in a.updates("available_commands_update") for c in u["availableCommands"]]
s.same("its own commands are told", {"compact", "usage", "goal", "plan"} - set(commands), set())
s.show("all of them", sorted(set(commands)))
s.tell(a)
s.end()
