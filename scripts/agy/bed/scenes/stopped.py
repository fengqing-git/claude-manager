"""The person stops the model in the midst of its words: agy keeps that step, with its number, and tells nothing of it
again, however the conversation goes on.

Relied on by what is kept of such a step (crates/cm-chat/src/agy/past/cut.rs)."""
import json
import time

from bed import ours
from bed.client import until
from bed.model import pause, run, say, script, think
from bed.scene import CLI, WORK, Scene, read
from bed.terminal import begin, type_in

s = Scene("stopped", settings={"trustedWorkspaces": [WORK]})
ours.launcher(s.key)


def told(client, since):
    """What the conversation is told as made of, and its words."""
    kinds = {"user_message_chunk": "user", "agent_message_chunk": "says", "agent_thought_chunk": "thinks", "tool_call": "runs"}
    updates = [update for update in client.updates(since=since) if update["sessionUpdate"] in kinds]
    return " ".join(kinds[update["sessionUpdate"]] for update in updates), json.dumps(updates)


def stop(client, words, sign):
    since = len(client.seen)
    turn = s.begin(client, talk, words)
    until(lambda: sign in client.said(since))
    time.sleep(0.3)
    client.tell("session/cancel", {"sessionId": talk})
    s.same("it is stopped", client.end_of(turn, 10)["result"]["stopReason"], "cancelled")
    return client.said(since).strip()


a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("WHOLE")], before="First. "))
half = script([think("Let me see."), say("HALF one "), pause(1), say("HALF two "), pause(9), say("never")], before="Second. ")
s.same("that much was seen", stop(a, half, "HALF two"), "HALF one HALF two")
a.close()

s.step("in a terminal")
screen = begin("--conversation", talk, env=s.key)
s.check("it goes on", type_in(screen, script([say("THIRD-ANSWER")], before="Third. "), "THIRD-ANSWER"))
s.check("it is left", screen.close())

s.step("in the app again")
b = s.app("b")
since, _ = s.load(b, talk)
kinds, words = told(b, since)
s.same("a message without an answer", kinds, "user says user user says")
s.check("nothing is told of the step", '"step-3"' not in words)
rows = [json.loads(line) for line in read(f"{CLI}/brain/{talk}/.system_generated/logs/transcript.jsonl").splitlines()]
s.same("agy has it for itself", [(row["step_index"], row["status"]) for row in rows if row["step_index"] == 3], [(3, "ERROR")])
s.check("a copy ends there as anywhere", "fork" in ours.ask("fork", conversation=talk, step=3, cwd=WORK)[0])
behind = script([say("I LOOK. "), run("echo tool")], [say("RESULT one "), pause(9), say("never")], before="Fourth. ")
s.has("behind a tool too", stop(b, behind, "RESULT one"), "I LOOK.", "RESULT one")
b.close()
c = s.app("c")
since, _ = s.load(c, talk)
s.same("nor of that one", told(c, since)[0], "user says user user says user says runs")
_, end = s.say(c, talk, script([say("GOES ON")], before="Fifth. "))
s.same("it goes on", end["stopReason"], "end_turn")
s.end()
