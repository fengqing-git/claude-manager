"""A command's name in the middle of what the person says: agy takes some for a command there too, which one cannot
see, unless a character without width stands before the stroke.

Relied on by the engine, which puts one there when the words are no command."""
from bed.scene import Scene

s = Scene("slashmid")
a = s.app()


def told(words):
    """What stood in the first request with the person's words, and how often the model was asked."""
    talk, _ = s.open(a)
    already = len(s.model.talks())
    s.say(a, talk, words)
    asked = s.model.talks()[already:]
    text = "".join(part.get("text", "") for part in asked[0]["contents"][-1]["parts"])
    s.show(repr(words), text, 1200)
    return text, len(asked)


MARK = "The user has marked this task with /goal"
text, asked = told("the path is /learn/this and /goal")
s.check("in the middle it counts, and the model is asked until it says that the goal is reached", MARK in text and asked > 1)
text, asked = told("the path is /learn/this and \u200b/goal")
s.check("with the character before it it does not", MARK not in text and asked == 1)
s.has("and the words stay as they are", told("\u200b/usage")[0], "/usage")
s.end()
