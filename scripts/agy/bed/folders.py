"""Two folders with instructions of their own, and a conversation in each."""
import json

from .model import run, say, script
from .scene import HOME, Scene, write

NAMES = ("pa", "pb")


def rules_in_two(name, *args):
    """The scene, and for each of three turns whose instructions the model was told."""
    for folder in NAMES:
        write(f"{HOME}/{folder}/AGENTS.md", f"RULES-OF-{folder}")
        write(f"{HOME}/{folder}/.git/HEAD", "ref: refs/heads/main\n")
    s = Scene(name)
    a = s.app(args=args)
    talks = [s.open(a, cwd=f"{HOME}/{folder}")[0] for folder in NAMES]
    seen = []
    for at, talk in ((0, talks[0]), (1, talks[1]), (0, talks[0])):
        s.say(a, talk, script([run("pwd")], [say("end")]))
        s.has("a command runs in its own folder", s.model.outputs()[-1], f"{HOME}/{NAMES[at]}\\r")
        told = json.dumps(s.model.talks()[-1])
        seen.append(tuple(f"RULES-OF-{folder}" for folder in NAMES if f"RULES-OF-{folder}" in told))
    return s, seen
