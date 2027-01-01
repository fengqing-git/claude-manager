"""Its own commands: two answer without the model, those of a terminal are words for the model here, and none that
does not exist is refused.

Relied on by the menu of commands, which offers what agy names and what is known to work."""
from bed.model import say, script
from bed.scene import Scene

s = Scene("slash")
a = s.app()
talk, _ = s.open(a)
s.say(a, talk, script([say("something")]))


def answered(words):
    """What came of it, and how often the model was asked."""
    already = len(s.model.talks())
    since, end = s.say(a, talk, words)
    s.show(words, a.said(since))
    return end["stopReason"], len(s.model.talks()) - already


s.same("the quota does without the model", answered("/usage"), ("end_turn", 0))
s.same("a summary takes its place", answered("/compact")[0], "end_turn")
for words in ("/rewind", "/clear", "/nonsense"):
    s.same(f"{words} goes to the model as it is", answered(words), ("end_turn", 1))
s.has("word for word", str(s.model.talks()[-1]["contents"][-1]), "/nonsense")
s.end()
