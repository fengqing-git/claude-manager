"""A copy of a conversation up to one of its turns: only one way to say which is heard, all others copy everything
without a word.

Relied on by rewinding and by forking."""
import json

from bed.model import say, script, think
from bed.scene import WORK, Scene

WORDS = ("First words. ", "Second words. ", "Third words. ")
s = Scene("forkpoint")
a = s.app()
talk, _ = s.open(a)
for words in WORDS:
    s.say(a, talk, script([think("hmm"), say(f"answer to {words}")], before=words))
ids = [update["messageId"] for update in a.updates("agent_message_chunk")]
s.same("each answer has a number", ids, ["step-1", "step-3", "step-5"])


def known(**more):
    """What the model of a copy that was asked for this way knows."""
    answer = a.ask("session/fork", {"sessionId": talk, "cwd": WORK, "mcpServers": [], **more})
    s.say(a, answer["result"]["sessionId"], "What was said?")
    return [words for words in WORDS if words in json.dumps(s.model.talks()[-1]["contents"])]


def meta(at):
    return {"_meta": {"jetbrains": {"air": {"fork": {"messageId": at}}}}}


s.same("a copy up to the second answer has two of them", known(**meta(ids[1])), list(WORDS[:2]))
s.same("up to the first one", known(**meta(ids[0])), list(WORDS[:1]))
for way in ({"_meta": {"jetbrains.air.fork": {"messageId": ids[0]}}}, {"_meta": {"jetbrains.air": {"fork": {"messageId": ids[0]}}}},
            {"messageId": ids[0]}, {"_meta": {"messageId": ids[0]}}):
    s.same(f"{json.dumps(way)} copies all", known(**way), list(WORDS))
s.end()
