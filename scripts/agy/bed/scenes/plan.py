"""A plan is a file that the model writes among agy's own; nothing asks the person about it. Each
change tells the whole of it, and a message in the mode for plans is told later with a word before
it that nobody sent.

Relied on by the engine, which makes the card with the plan."""
from bed.model import call, say, script
from bed.scene import CLI, Scene, read

TEXT = "# Plan\n\n1. do it\n"
BETTER = "# Plan\n\n1. do it well\n"
BEST = "# Plan\n\n1. do it well and fast\n"
s = Scene("plan")
a = s.app()
talk, _ = s.open(a)
a.ask("session/set_mode", {"sessionId": talk, "modeId": "plan"})
path = f"{CLI}/brain/{talk}/implementation_plan.md"
words = {"RequestFeedback": True, "Summary": "bed plan", "UserFacing": True}


def edit(old, new, **more):
    return call("edit_file", Path=path, Edits=[{"Target": old, "Replacement": new}], **more)


def written(since):
    calls = [told for told in a.updates(None, since) if told["sessionUpdate"].startswith("tool_call")]
    return [part["newText"] for told in calls for part in told.get("content") or [] if part["type"] == "diff"]


s.step("written, and changed")
first = script(
    [call("write_file", Path=path, Content=TEXT, ArtifactMetadata=words)],
    [edit("do it", "do it well", ArtifactMetadata=words)],
    [say("please look")])
since, end = s.say(a, talk, first)
s.same("the file is there", read(path), BETTER)
s.same("nobody was asked", a.questions(since) + a.questions(since, "elicitation/create"), [])
shown = a.updates("tool_call", since)[0]
s.same("the words about it come with the call", (shown["rawInput"]["Path"], shown["rawInput"]["ArtifactMetadata"]), (path, words))
s.same("and each change tells all of it", written(since), [TEXT, BETTER])
s.same("the turn ends as any other", (a.said(since).strip(), end["stopReason"]), ("please look", "end_turn"))

s.step("the person wants it otherwise")
second = script([edit("well", "well and fast")], [say("changed")])
since, end = s.say(a, talk, second)
s.same("nothing has to be said about it again", (written(since), end["stopReason"]), ([BEST], "end_turn"))

s.step("the person says yes")
a.ask("session/set_mode", {"sessionId": talk, "modeId": "accept-edits"})
yes = "I approve the plan. Implement it."
since, end = s.say(a, talk, yes)
s.same("that is a message", end["stopReason"], "end_turn")
a.close()

s.step("loaded")
b = s.app("b")
since, _ = s.load(b, talk)
asked = b.said(since, "user_message_chunk")
s.same("agy's own word stands before those in the mode for plans", asked, f"/plan {first}/plan {second}{yes}")
s.end()
