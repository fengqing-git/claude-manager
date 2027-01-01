"""Where the person's key goes: every command that agy runs has it in its environment, and agy keeps none itself.

Relied on by the relay, which hides the key in all that agy says, and by our launcher, which hands it over at each
start."""
import os
import subprocess

from bed.client import INIT
from bed.model import run, say, script
from bed.scene import CLI, HOME, KEY, SETTINGS, WORK, Scene

LOOK = f"env | grep -c {KEY}"


def files():
    """Those of agy's that have the key in them."""
    found = subprocess.run(["grep", "-rlaF", KEY, f"{HOME}/.gemini"], capture_output=True, text=True).stdout
    return sorted({line.removeprefix(f"{CLI}/").split("/")[0] for line in found.splitlines()})


s = Scene("keyleak")
a = s.app()
talk, _ = s.open(a)
s.same("agy writes the key down nowhere", files(), [])
s.say(a, talk, script([run(LOOK)], [say("end")]))
s.check("a command has it", "output:\\n0" not in s.model.outputs()[-1])
s.say(a, talk, script([run("env")], [say("end")]))
s.same("and with a look at it, the conversation", files(), ["brain", "conversations"])
a.close()

s.step("given with the request to sign in")
os.remove(SETTINGS)
b = s.app("b", env={"GEMINI_API_KEY": ""})
s.same("it is taken", b.ask("authenticate", {"methodId": "gemini-api-key", "_meta": {"apiKey": KEY}})["result"], {})
other, _ = s.open(b)
s.say(b, other, script([run(LOOK)], [say("end")]))
s.check("a command has it just as well", "output:\\n0" not in s.model.outputs()[-1])
b.close()
c = s.app("c", init=INIT, env={"GEMINI_API_KEY": ""})
answer = c.ask("session/new", {"cwd": WORK, "mcpServers": []})
s.same("another program does not know it", answer["error"]["message"], "Authentication required")
s.end()
