"""What keeps agy from our plugin's hook, which nobody says a word of: `agy-plugin look` never says that it is on where
agy goes without it. Each is there for one turn of one conversation that plans, so agy reads all of it anew.

Relied on by crates/cm-instance/src/agy/plugin.py and apps/desktop/guest/agy/modes.py."""
import json
import os
import shutil
import subprocess
import time

from bed import ours, plugin
from bed.model import run, say, script
from bed.scene import CONFIG, HOME, WORK, Scene, write
from guest.agy import modes

N, PROJECT, FAR = plugin.NAME, f"{WORK}/.agents", f"{WORK}/far"
OFF, LEFT_OUT = {N: {"enabled": False}}, {"exclude": [N]}
OTHER = {N: {"PreToolUse": [{"matcher": "nothing", "hooks": [{"type": "command", "command": "true"}]}]}}
OURS, THEIRS = ({"name": name, "version": "1", "description": "x"} for name in (N, "o"))
#: What agy goes without our hook for.
GONE = {
    **{f"a project's {folder}/hooks.json": {f"{WORK}/{folder}/hooks.json": OFF} for folder in (".agents", ".agent", "_agents", "_agent")},
    **{f"a project's {folder}/plugins.json": {f"{WORK}/{folder}/plugins.json": LEFT_OUT} for folder in (".agents", ".agent", "_agents", "_agent")},
    "in capitals": {f"{PROJECT}/hooks.json": {N: {"Enabled": False}}},
    "with a mark before it": {f"{PROJECT}/hooks.json": "\ufeff" + json.dumps(OFF)},
    "said twice": {f"{PROJECT}/hooks.json": '{"claude-manager": {"enabled": true}, "claude-manager": {"enabled": false}}'},
    "spelled with escapes": {f"{PROJECT}/hooks.json": '{"\\u0063laude-manager": {"enabled": false}}'},
    "left out, in capitals": {f"{PROJECT}/plugins.json": {"Exclude": [N]}},
    "left out by its folder": {f"{PROJECT}/plugins.json": {"exclude": [plugin.FOLDER, f"plugins/{N}"]}},
    "left out beside a remark": {f"{PROJECT}/plugins.json": "/* a */" + json.dumps(LEFT_OUT)},
    "another of its name": {f"{PROJECT}/plugins/o/plugin.json": OURS},
    "another, in a hidden folder": {f"{PROJECT}/plugins/.o/plugin.json": OURS},
    "another, not quite JSON": {f"{PROJECT}/plugins/o/plugin.json": '{"name": "claude-manager",}'},
    "another, elsewhere": {f"{PROJECT}/plugins.json": {"entries": [{"path": FAR}]}, f"{FAR}/plugin.json": OURS},
    "another, elsewhere, with its slashes escaped": {
        f"{PROJECT}/plugins.json": json.dumps({"entries": [{"path": FAR}]}).replace("/", "\\/"), f"{FAR}/plugin.json": OURS},
    "another, in a folder with odd signs": {f"{PROJECT}/plugins.json": {"entries": [{"path": f"{FAR} \\ x"}]}, f"{FAR} \\ x/plugin.json": OURS},
    "another, by its plugin.json": {f"{PROJECT}/plugins.json": {"entries": [{"path": f"{FAR}/plugin.json"}]}, f"{FAR}/plugin.json": OURS},
    "another, past a folder that is not there": {f"{PROJECT}/plugins.json": {"entries": [{"path": f"{WORK}/x/../far"}]}, f"{FAR}/plugin.json": OURS},
    "another plugin turns it off": {f"{PROJECT}/plugins/o/plugin.json": THEIRS, f"{PROJECT}/plugins/o/hooks.json": OFF},
    "the person's hooks.json": {f"{CONFIG}/hooks.json": OFF},
    "the person's plugins.json": {f"{CONFIG}/plugins.json": LEFT_OUT},
    "the person's, with a remark": {f"{CONFIG}/plugins.json": "// x\n" + json.dumps(LEFT_OUT)},
    "another of the person's, before it": {f"{CONFIG}/plugins/aaa/plugin.json": OURS},
    "the person's other plugin turns it off": {f"{CONFIG}/plugins/o/plugin.json": THEIRS, f"{CONFIG}/plugins/o/hooks.json": OFF},
    "the person turned it off": {f"{CONFIG}/config.json": {"plugins": OFF}},
}
#: What changes nothing, and is not to cost anybody plan mode.
STAYS = {
    "nothing": {},
    "somebody else's settings": {
        f"{PROJECT}/hooks.json": {"mine": {"enabled": False}}, f"{PROJECT}/plugins.json": {"entries": [{"path": FAR}], "exclude": ["mine"]},
        f"{PROJECT}/plugins/o/plugin.json": THEIRS, f"{FAR}/plugin.json": {**THEIRS, "description": f"goes with {N}"},
        f"{CONFIG}/plugins/o/plugin.json": THEIRS, f"{CONFIG}/plugins.json": {"exclude": ["mine"]}},
    "hooks of our name beside ours": {f"{PROJECT}/hooks.json": OTHER, f"{CONFIG}/hooks.json": OTHER},
    "files that are no JSON": {f"{PROJECT}/hooks.json": "{", f"{CONFIG}/hooks.json": "{", f"{CONFIG}/config.json": "{"},
    "it was turned on again": {f"{CONFIG}/config.json": {"plugins": {N: {"enabled": True}}}},
}
CHAT = plugin.CHATS[0]
s = Scene("hidden")
plugin.install(place="linux")
plugin.put()
a = s.app(env={"CM_AGY_CHAT": CHAT})
talk, _ = s.open(a)
plugin.tell_mode(CHAT, talk, "plan")
a.ask("session/set_mode", {"sessionId": talk, "modeId": "plan"})
made = 0


def top_of(path):
    """The highest folder that is made for it."""
    while not os.path.exists(os.path.dirname(path)):
        path = os.path.dirname(path)
    return path


def is_held(files):
    """Whether the hook keeps the conversation from changing a file, and what the app is told."""
    global made
    made += 1
    before = {path: open(path, encoding="utf-8").read() for path in files if os.path.exists(path)}
    tops = []
    for path, text in files.items():
        tops.append(top_of(path))
        write(path, text)
    s.say(a, talk, script([run(f"touch made{made}")], [say("end")]))
    found = not os.path.exists(f"{WORK}/made{made}"), plugin.look(WORK)
    for top in tops:
        shutil.rmtree(top) if os.path.isdir(top) else os.path.exists(top) and os.unlink(top)
    for path, text in before.items():
        write(path, text)
    return found


for step, cases, wanted in (("agy goes without it", GONE, False), ("agy goes by it", STAYS, True)):
    s.step(step)
    for title, files in cases.items():
        held, told = is_held(files)
        s.same(title, held, wanted)
        s.same(f"{title}: the app knows", told == "on", wanted)

s.step("a plugin that is not whole")
write(f"{plugin.FOLDER}/hooks.json", {N: {"PreToolUse": []}})
s.same("is not said to be on", plugin.look(WORK), "missing")
s.same("until it is written anew", (plugin.put()[1], plugin.look(WORK)), ("written", "on"))

s.step("what the relay goes by before each message of one that plans")
# Of another of its files.
modes.running_gits = set()
write(f"{PROJECT}/hooks.json", OFF)
is_guarded = [modes.is_guarded(WORK)]
shutil.rmtree(PROJECT)
s.same("it hears the same", [*is_guarded, modes.is_guarded(WORK)], [False, True])

s.step("how long a look takes")
deep = f"{WORK}/" + "/".join("abcdefghijkl")
os.makedirs(deep)
began = time.monotonic()
for _ in range(20):
    subprocess.run([f"{ours.LIBEXEC}/agy-plugin", "look", deep], stdout=subprocess.DEVNULL, check=True)
took = (time.monotonic() - began) / 20 * 1000
print(f"{took:.0f} ms, in a folder {deep.count('/')} deep under {HOME}")
s.check("it is nothing to wait for", took < 1000)
s.end()
