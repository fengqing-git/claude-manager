"""Messages as the app hands them over: a character without width stands before every name of a command but the one the
person begins with. What agy lists as commands, and how such words come back when the conversation is loaded.

Relied on by the engine, which takes the character out again."""
from bed.model import say
from bed.scene import Scene

s = Scene("guarded", acts=lambda body: [say("Bed title" if "title generator" in str(body.get("systemInstruction")) else "ok")])
a = s.app()
talk, _ = s.open(a)
SAID = ["the log says\n\u200b/goal once, and \u200b/tmp too", "/plan the \u200b/goal way", "\u200b/usage of another conversation"]
for words in SAID:
    already = len(s.model.talks())
    since, _ = s.say(a, talk, words)
    s.same("the model is asked once", len(s.model.talks()) - already, 1)
    asked = "".join(part.get("text", "") for part in s.model.talks()[-1]["contents"][-1]["parts"])
    s.has("with the words as they were said", asked, words.replace("\u200b", ""))
listed = a.updates("available_commands_update")
s.check("agy says what a message can begin with", listed and {"goal", "compact", "usage"} <= {c["name"] for c in listed[0]["availableCommands"]})
a.close()

s.step("loaded")
b = s.app("b")
since, _ = s.load(b, talk)
told = [update["content"]["text"] for update in b.updates("user_message_chunk", since)]
s.same("the character is there yet, and a command stands apart", told, [SAID[0], "/plan", " the \u200b/goal way", SAID[2]])
s.end()
