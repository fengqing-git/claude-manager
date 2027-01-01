"""What agy asks before it runs a command or changes a file, what it shows of it, and that it only offers
to allow or refuse this once.

Relied on by the engine's cards for commands and files, and by what it remembers itself for a conversation."""
from bed.model import call, run, say, script
from bed.scene import HOME, SETTINGS, WORK, Scene, read, write

s = Scene("approve")
a = s.app()
talk, _ = s.open(a)

s.step("a command")
command = "echo hi > made.txt; cat made.txt; touch /home/lab/outside"
since, end = s.say(a, talk, script([say("I will run it."), run(command)], [say("done")]))
s.same("the turn ends by itself", end["stopReason"], "end_turn")
s.same("the person is asked once", len(a.questions(since)), 1)
asked = a.questions(since)[0]
s.same("with the command as the title", asked["toolCall"]["title"], command)
s.same("there is no way to always allow", [(o["optionId"], o["kind"]) for o in asked["options"]],
       [("allow", "allow_once"), ("deny", "reject_once")])
states = [u["status"] for u in a.updates("tool_call", since) + a.updates("tool_call_update", since)]
# The first word of it is sometimes the second already.
s.same("a call goes from asked to running to done", states[-3:], ["pending", "in_progress", "completed"])
s.check("and may run before it is asked for", states[:-3] in ([], ["in_progress"]))
s.has("the model gets what the command printed", s.model.outputs(), "exited with code 0", "hi")

s.step("files")
new, outside = f"{WORK}/new.txt", f"{HOME}/other/notes.txt"
write(outside, "theirs")
since, _ = s.say(a, talk, script(
    [call("write_file", Path=new, Content="one\ntwo\n")], [call("edit_file", Path=new, Target="two", Replacement="three")],
    [call("read_file", Path=new)], [call("read_file", Path=outside)], [say("written")]))
s.same("the file is changed", read(new), "one\nthree\n")
kinds = [q["toolCall"]["kind"] for q in a.questions(since)]
s.same("it asks for each change, and for what is outside, not for reading here", kinds, ["edit", "edit", "read"])
shown = [part for q in a.questions(since)[:2] for part in q["toolCall"].get("content") or []]
s.same("each change is shown before, of an edit the place alone", [(d["type"], d.get("oldText"), d["newText"]) for d in shown],
       [("diff", None, "one\ntwo\n"), ("diff", "two", "three")])

s.step("the same command again")
since, _ = s.say(a, talk, script([run("echo again")], [run("echo again")], [say("twice")]))
s.same("nothing is remembered from one time to the next", len(a.questions(since)), 2)
s.same("nor written into its settings", read(SETTINGS), '{"modelProvider": "gemini"}')
s.tell(a)
s.end()
