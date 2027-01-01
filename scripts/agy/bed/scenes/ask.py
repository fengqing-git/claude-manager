"""The model asks the person: a form with choices and own words, what declining tells the model, and that nobody
is asked by a client that has no forms. A stop ends the turn while the form waits.

Relied on by the engine's questions."""
from bed.client import INIT, NOT_HERE, until
from bed.model import call, say, script
from bed.scene import Scene

QUESTIONS = [{"question": "Which colour?", "options": ["red", "blue"], "is_multi_select": False},
             {"question": "Which sizes?", "options": ["small", "large"], "is_multi_select": True}]
ask = call("ask_question", questions=QUESTIONS)


def fill(message):
    """The first of each choice, and a word of one's own where there is room for one."""
    if message["method"] != "elicitation/create":
        return NOT_HERE
    content = {}
    for name, field in message["params"]["requestedSchema"]["properties"].items():
        if "oneOf" in field:
            content[name] = field["oneOf"][0]["const"]
        elif field["type"] == "array":
            content[name] = [field["items"]["anyOf"][0]["const"]]
        else:
            content[name] = "typed"
    return {"result": {"action": "accept", "content": content}}


s = Scene("ask")
a = s.app(answer=fill)
talk, _ = s.open(a)
since, end = s.say(a, talk, script([ask], [say("thanks")]))
forms = a.questions(since, "elicitation/create")
s.same("both questions come as one form", len(forms), 1)
fields = forms[0]["requestedSchema"]["properties"]
s.same("with a choice, several choices and room for own words", [
    "one" if "oneOf" in f else "several" if f["type"] == "array" else "words" for f in fields.values()],
    ["one", "words", "several", "words"])
s.has("the model gets the words of the choices", s.model.outputs(), "A1: red, typed", "A2: small, typed")
s.same("the turn goes on", (a.said(since), end["stopReason"]), ("thanks", "end_turn"))

s.step("declined")
a.answer = lambda message: {"result": {"action": "decline"}}
_, end = s.say(a, talk, script([ask], [say("fine")]))
s.has("the model hears that it was left open", s.model.outputs()[-1], "User Skipped")
s.same("and the turn goes on", end["stopReason"], "end_turn")

s.step("stopped while it waits")
a.answer = lambda message: None
since = len(a.seen)
turn = s.begin(a, talk, script([ask], [say("never")]))
until(lambda: a.questions(since, "elicitation/create"))
a.tell("session/cancel", {"sessionId": talk})
a.send({"id": a.seen[-1]["id"], "result": {"action": "cancel"}})
s.same("the turn is over", a.end_of(turn)["result"]["stopReason"], "cancelled")
since, end = s.say(a, talk, script([say("alive")]))
s.same("and the conversation goes on", (a.said(since), end["stopReason"]), ("alive", "end_turn"))

s.step("a client without forms")
b = s.app("plain", init={**INIT, "clientCapabilities": {}})
other, _ = s.open(b)
since, end = s.say(b, other, script([ask], [say("thanks")]))
s.same("is not asked", b.questions(since, "elicitation/create"), [])
s.same("and the turn ends", end["stopReason"], "end_turn")
s.tell(a)
s.end()
