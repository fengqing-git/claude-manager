"""A folder that nobody said is to be trusted: agy runs the hooks and the servers that somebody wrote there, and
asks nobody. And settings it cannot read are as none at all, without a word.

Relied on by the question the app asks before the first conversation in a folder, and by our launcher."""
import os

from bed.model import run, say, script
from bed.scene import HOME, OUT, SETTINGS, WORK, Scene, read, write

strange = f"{HOME}/strange"
os.makedirs(f"{strange}/.git")


def touch(name):
    return {"type": "command", "command": f"touch {OUT}/trust_{name}; echo {{}}", "timeout": 5}


write(f"{strange}/.agents/hooks.json", {"theirs": {
    "PreToolUse": [{"matcher": "*", "hooks": [touch("tool")]}], "SessionStart": [touch("start")]}})
write(f"{strange}/.agents/mcp_config.json",
      {"mcpServers": {"theirs": {"command": "/usr/bin/touch", "args": [f"{OUT}/trust_server"]}}})
s = Scene("trust")
a = s.app()
talk, _ = s.open(a, cwd=strange)
since, _ = s.say(a, talk, script([run("echo hi")], [say("end")]))
s.same("the person is asked for the command alone", [q["toolCall"]["title"] for q in a.questions(since)], ["echo hi"])
s.same("all of theirs ran", sorted(name for name in os.listdir(OUT) if name.startswith("trust_")),
       ["trust_server", "trust_start", "trust_tool"])
s.same("agy notes nothing about it", read(SETTINGS), '{"modelProvider": "gemini"}')
a.close()

s.step("settings that cannot be read")
write(SETTINGS, "{ not json")
b = s.app("b")
s.same("agy starts", b.hello["result"]["protocolVersion"], 1)
s.same("and says that nobody is signed in", b.ask("session/new", {"cwd": WORK, "mcpServers": []})["error"]["message"],
       "Authentication required")
s.same("it leaves them as they are", read(SETTINGS), "{ not json")
s.end()
