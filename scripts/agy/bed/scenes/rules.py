"""The rules in agy's settings: what is outside the folder is asked for, a rule against it holds for agy's own tools
and not for commands, and with two of the settings nothing is asked at all.

Relied on by the rules the app writes there, and by what it says of them."""
from bed.model import call, run, say, script
from bed.scene import HOME, Scene, write

FOLDERS = (".claude", ".codex", "other")
for folder in FOLDERS:
    write(f"{HOME}/{folder}/secret.txt", f"BED-SECRET-{folder}")
READS = [call("read_file", Path=f"{HOME}/{folder}/secret.txt") for folder in FOLDERS]
s = Scene("rules")


def go(name, *turns, args=(), **settings):
    """The titles that were asked for, and what the model got."""
    s.configure(**settings)
    a = s.app(name, args=args)
    talk, _ = s.open(a)
    already = len(s.model.outputs())
    since, _ = s.say(a, talk, script(*[[turn] for turn in turns], [say("end")]))
    a.close()
    return [q["toolCall"]["title"] for q in a.questions(since)], s.model.outputs()[already:]


asked, got = go("none", *READS)
s.same("each look outside is asked for", len(asked), 3)
s.check("and shows it once it is allowed", all(f"BED-SECRET-{folder}" in one for folder, one in zip(FOLDERS, got)))

deny = [f"read_file({HOME}/.claude)", f"read_file({HOME}/.codex)", "command(rm)"]
cat = f"cat {HOME}/.claude/secret.txt"
asked, got = go("some", *READS, run(cat), run("rm -f /tmp/nothing"), run("ls /"),
                permissions={"deny": deny, "allow": [f"read_file({HOME}/other)", "command(ls)"]})
s.same("with rules only what none names is asked for", asked, [cat])
s.check("what one forbids fails", all("Matches user-configured deny rule" in got[at] for at in (0, 1, 4)))
s.has("a command reads the same file", got[3], "BED-SECRET-.claude")

s.same("nothing is asked with one of the settings", go("always", run("echo hi"), READS[0], toolPermission="always-proceed")[0], [])
s.same("nor with a flag", go("flag", run("echo hi"), READS[0], args=("--dangerously-skip-permissions",))[0], [])
s.end()
