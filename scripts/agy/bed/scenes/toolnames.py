"""All the tools agy has of its own, in either mode and for a subagent: each is known to the app's hook, by whether it
may be used while a conversation plans. A new release with a new one is to be looked at.

Relied on by crates/cm-instance/src/builds/agy_guard.py."""
from bed import ours
from bed.model import call, pause, say, script
from bed.scene import Scene

known = {}
exec(compile(ours.text(*(ours.BUILDS / part for part in ours.GUARD)).replace('if __name__ == "__main__":', "if False:"),
             "agy_guard", "exec"), known)
JUDGED = {"run_command", "manage_task", "call_mcp_tool", *known["WRITING"]}
s = Scene("toolnames")
a = s.app()
talk, _ = s.open(a)


def declared(value):
    """The names in a request, wherever they are."""
    if isinstance(value, list):
        return set().union(*map(declared, value))
    if not isinstance(value, dict):
        return set()
    here = {one["name"] for one in value.get("functionDeclarations", [])}
    return here.union(*map(declared, value.values()))


s.say(a, talk, "hello")
a.ask("session/set_mode", {"sessionId": talk, "modeId": "plan"})
s.say(a, talk, script([call("invoke_subagent", TypeName="self", Role="Helper", Prompt=script([say("child")]))], [pause(1), say("w")], [say("done")]))
names = set().union(*(declared(body.get("tools")) for body in s.model.talks()))
s.show("they are", sorted(names), 2000)
s.check("there are some", {"run_command", "write_file"} <= names)
s.same("the hook knows each", sorted(names - JUDGED - known["HARMLESS"] - set(known["CHANGING"])), [])
s.end()
