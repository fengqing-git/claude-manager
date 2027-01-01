"""Nobody is signed in: agy starts, and says so with an error of its own at the first conversation.

Relied on by the relay, which asks the person to sign in then."""
from bed.scene import WORK, Scene, write, SETTINGS

s = Scene("signedout")
write(SETTINGS, "{}")
a = s.app(env={"GEMINI_API_KEY": ""})
s.same("it says hello", a.hello["result"]["protocolVersion"], 1)
wanted = {"code": -32000, "message": "Authentication required"}
s.same("no conversation opens", a.ask("session/new", {"cwd": WORK, "mcpServers": []})["error"], wanted)
s.same("nor is there a list", a.ask("session/list", {})["error"], wanted)
s.same("its command says it too", s.command("login", "--status", env={"GEMINI_API_KEY": ""})[0], 1)
s.same("it ends as it should", a.close(), 0)
s.end()
