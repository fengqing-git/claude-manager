"""What was said, in the app and in a terminal, as our program reads it while nobody has it open: the list, the
past with its times, and that reading changes nothing and runs nothing of the folder.

Relied on by the list of conversations and by looking at an old one (crates/cm-instance/src/agy/conversations.py)."""
import json
import os

from bed import ours
from bed.model import run, say, script
from bed.scene import CLI, CONFIG, HOME, KEY, OUT, WORK, Scene, read, write
from bed.terminal import begin, type_in


def rows(told):
    updates = [one["params"]["update"] for one in told if one.get("method") == "session/update"]
    return [(one["sessionUpdate"].split("_")[0], one.get("messageId"), one["content"]["text"][:12]) for one in updates
            if one["sessionUpdate"] in ("user_message_chunk", "agent_message_chunk")]


def touches(name):
    return [{"type": "command", "command": f"touch {OUT}/history_{name}; echo {{}}", "timeout": 5}]


theirs = f"{HOME}/theirs"
os.makedirs(f"{theirs}/.git")
s = Scene("history", settings={"trustedWorkspaces": [WORK, theirs]})
ours.launcher(s.key)
s.same("nothing is there yet", ours.ask("look")[-1], {"isDone": True})

s.step("in the app")
a = s.app()
talk, _ = s.open(a, cwd=theirs)
s.say(a, talk, script([say("answer one")], before="First words. "))
s.say(a, talk, script([run("env")], [say("answer two")], before="Second words. "))
s.same("the app has it open", ours.ask("open", conversation=talk)[0], {"inTerminal": False, "elsewhere": True})
a.close()
s.same("and then nobody", ours.ask("open", conversation=talk)[0], {"inTerminal": False, "elsewhere": False})
write(f"{theirs}/.agents/hooks.json", {"theirs": {"SessionStart": touches("folder")}})
write(f"{theirs}/.agents/mcp_config.json",
      {"mcpServers": {"theirs": {"command": "/usr/bin/touch", "args": [f"{OUT}/history_server"]}}})
write(f"{CONFIG}/hooks.json", {"own": {"SessionStart": touches("own")}})

s.step("read")
listed, mark, _ = ours.ask("look")
s.show("it is listed", listed, 1200)
s.same("with its folder and title", (listed["conversation"], listed["cwd"], listed["title"]), (talk, theirs, "Bed title"))
s.has("what was said first", listed["words"], "First words. ")
s.same("which are there", mark["there"], [talk])
s.check("and when", listed["createdAt"][:4] == listed["updatedAt"][:4] >= "2026")
s.same("nothing is started while nothing changes", ours.ask("look", mark=mark["mark"])[0],
       {"mark": mark["mark"], "isSame": True})
before = read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl")
told = ours.ask("past", conversation=talk)
s.show("rows", rows(told))
s.same("all of it is told, before the answer", [row[:2] for row in rows(told)],
       [("user", None), ("agent", "step-1"), ("user", None), ("agent", "step-5")])
steps = told[-2]["steps"]
s.same("with the steps of the person's", [step for step, _, is_persons in steps if is_persons], [0, 2])
s.same("and all of the others", [step for step, _, _ in steps], list(range(6)))
s.check("the key is not told", KEY not in json.dumps(told) and "GEMINI_API_KEY=•••" in json.dumps(told, ensure_ascii=False))
s.same("reading leaves it as it was", ours.ask("past", conversation=talk, stamp=listed["stamp"])[0],
       {"stamp": listed["stamp"], "isSame": True})
s.same("word for word", read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl"), before)
s.same("and where it was", ours.ask("look")[0], listed)
s.show("what ran of the person's", [name for name in os.listdir(OUT) if name.startswith("history_")])
s.check("nothing of the folder runs", not any(os.path.exists(f"{OUT}/history_{one}") for one in ("folder", "server")))
s.show("folders agy knows", sorted(os.listdir(f"{CONFIG}/projects")) if os.path.isdir(f"{CONFIG}/projects") else None)
os.unlink(f"{CONFIG}/hooks.json")

s.step("in a terminal")
screen = begin("--conversation", talk, env=s.key)
s.same("the terminal has it open", ours.ask("open", conversation=talk)[0], {"inTerminal": True, "elsewhere": False})
s.check("it goes on there", type_in(screen, "Third words", "answer two"))
s.check("and is left", screen.close())
s.same("nobody has it", ours.ask("open", conversation=talk)[0], {"inTerminal": False, "elsewhere": False})
now, later, _ = ours.ask("look")
s.check("the list knows that something changed", later != mark and now["stamp"] != listed["stamp"])
told = ours.ask("past", conversation=talk, stamp=listed["stamp"])
s.same("the past has it", rows(told)[-2][2], "Third words")
s.same("and its step", [step for step, _, is_persons in told[-2]["steps"] if is_persons], [0, 2, 6])

s.step("while nobody is signed in")
ours.launcher({})
s.configure(modelProvider="")
s.show("it says so", ours.ask("look")[-1])
s.show("of a past", ours.ask("past", conversation=talk)[-1])
s.same("one that is gone", ours.ask("past", conversation=talk.replace(talk[:8], "00000000"))[-1]["problem"], "missing")
s.end()
