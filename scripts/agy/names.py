"""What agy writes in `~/.gemini`: in its own folder by the lists of `remove.sh`, which says of each name
whose it is and sets aside what is on none of them, and beside it by the list here. Only the names right
in these folders are looked at. A new release may write new ones."""

from fnmatch import fnmatchcase
import re

import pin

REMOVE = pin.REPO / "crates/cm-instance/src/agy/remove.sh"
BLOCK = re.compile(r"^    case \$\{entry##\*/\} in\n(.*?)^    esac$", re.S | re.M)
KINDS = ("theirs", "records", "worktrees", "agys")
OWN = "antigravity-cli"
# Google's other programs have these in common: our removal leaves them, and a copy of an account takes
# along only what is on a list of its own. One that is new here may want a word in either.
SHARED = {
    "": [OWN, "config", "removed-antigravity-cli*"],
    "config": [".migrated", "config.json", "mcp_config.json", "plugins", "projects"],
}


def lists(text=None):
    """The names of each kind, as patterns of the shell."""
    text = REMOVE.read_text(encoding="utf-8") if text is None else text
    found = BLOCK.search(text)
    arms = re.sub(r"^\s*#.*\n", "", found[1], flags=re.M).replace("\\\n", " ").split(";;") if found else []
    names = [[name.strip() for name in arm.partition(")")[0].split("|")] for arm in arms if arm.strip()]
    if len(names) != len(KINDS) + 1 or names[-1] != ["*"]:
        raise SystemExit(f"remove.sh is written in another way: {names}")
    return dict(zip(KINDS, names))


def strangers(gemini, put=()):
    """What is in the folder `gemini` and on none of the lists, by its path there; but for what lies on
    the way to one of `put`, which somebody else wrote."""
    known = {**SHARED, OWN: [pattern for kind in lists().values() for pattern in kind]}
    found = [f"{place}/{path.name}".lstrip("/") for place in known if (gemini / place).is_dir()
             for path in (gemini / place).iterdir() if not any(fnmatchcase(path.name, one) for one in known[place])]
    return sorted(path for path in found if not any(f"{one}/".startswith(f"{path}/") for one in put))
