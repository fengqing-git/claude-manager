"""The modes: what each asks for, that planning is only a request to the model, and that the model, how hard it
thinks and the mode can change at any time.

Relied on by the choices above the box, and by the engine, which holds edits back while planning."""
from bed.model import call, pause, run, say, script
from bed.scene import WORK, Scene, option_of

s = Scene("modes")
a = s.app()
talk, _ = s.open(a)


def choose(name, value):
    return a.ask("session/set_config_option", {"sessionId": talk, "configId": name, "value": value})


def asked(turn):
    since, _ = s.say(a, talk, script([turn], [say("ok")]))
    return len(a.questions(since))


def file(name):
    return call("write_file", Path=f"{WORK}/{name}", Content="x")


s.same("by default a file is asked for", asked(file("a.txt")), 1)
s.check("planning", "result" in choose("mode", "plan"))
s.same("asks for one as well, and does not forbid it", asked(file("b.txt")), 1)
s.has("it is one word before what the person said", str(s.model.talks()[-1]["contents"]), "/plan BED:")
s.check("accepting edits", "result" in choose("mode", "accept-edits"))
s.same("asks for no file", asked(file("c.txt")), 0)
s.same("but for a command", asked(run("echo hi")), 1)
s.same("there is no other mode here", choose("mode", "auto")["error"]["code"], -32602)

s.step("the model and how hard it thinks")
answer = choose("model", "gemini-3.6-flash")
s.same("the answer has all choices anew", {o["id"]: o["currentValue"] for o in answer["result"]["configOptions"]}["model"], "gemini-3.6-flash")
answer = choose("thought_level", "low")
s.check("which differ by the model", "low" in option_of(answer["result"], "thought_level"))
turn = s.begin(a, talk, script([say("a"), pause(1.5), say("b")]))
s.check("the mode changes while it works", "result" in choose("mode", "default"))
a.end_of(turn)
s.has("the next request goes to that model", s.model.asked[-1]["path"], "gemini-3.6-flash")
s.end()
