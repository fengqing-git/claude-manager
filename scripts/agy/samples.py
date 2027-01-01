"""What a scene recorded: made into a sample for tests, and compared with another release's.

A recording has a line for each message, both ways and in order: `ms`, `client` (which program), `from`
(`client` is us, `server` is agy) and `message`."""

import json
from pathlib import Path
import re

ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
# Numbers that are the time, or a port, and so differ from run to run.
CALL = re.compile(r"\bc\d{19}\b")
ADDRESS = re.compile(r"127\.0\.0\.1:\d+")
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:\d\d)")
# Fields that say one of a few things.
STATES = {
    "sessionUpdate", "type", "status", "kind", "stopReason", "currentValue", "currentModeId", "optionId", "mode",
    "protocolVersion", "category", "code",
}


def sample(text):
    """The same recording with the ids by their order, one time and one port, so that it says nothing of
    the computer and a new one differs only where agy does."""
    ids, calls = {}, {}

    def number(found, known, form):
        return known.setdefault(found[0], form.format(len(known) + 1))

    text = ID.sub(lambda found: number(found, ids, "00000000-0000-4000-8000-{:012}"), text)
    text = CALL.sub(lambda found: number(found, calls, "call-{}"), text)
    text = TIME.sub("2026-01-01T00:00:00Z", ADDRESS.sub("127.0.0.1:8099", text))
    lines = [json.loads(line) for line in text.splitlines()]
    return "".join(f"{json.dumps(line | {'ms': 0}, ensure_ascii=False)}\n" for line in lines)


def keep(recording, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(sample(recording.read_text(encoding="utf-8")), encoding="utf-8")


def _collect(value, place, found, key=""):
    if isinstance(value, dict):
        for name, inner in value.items():
            _collect(inner, f"{place}.{'*' if ID.fullmatch(name) or '/' in name else name}", found, name)
    elif isinstance(value, list):
        for inner in value:
            _collect(inner, f"{place}[]", found, key)
    else:
        is_state = key in STATES and isinstance(value, (str, int)) and not isinstance(value, bool)
        found.add(f"{place}: {value if is_state and len(str(value)) < 40 else type(value).__name__}")


def forms(text):
    """Each form that something agy said has: where it stands, and its kind or, of a state, the word."""
    asked, found = {}, set()
    for entry in map(json.loads, text.splitlines()):
        message, who = entry["message"], entry["client"]
        number = message.get("id")
        if entry["from"] == "client":
            if "method" in message:
                asked[who, number] = message["method"]
            continue
        if "method" not in message:
            answer = message.get("result", message.get("error"))
            _collect(answer, f"{asked.get((who, number))} {'->' if 'result' in message else '!!'} ", found)
            continue
        update = (message.get("params") or {}).get("update") or {}
        kind = f"[{update['sessionUpdate']}]" if update else ""
        _collect(update or message.get("params"), f"{message['method']}{kind} ", found)
    return found


def compare(before, after):
    """`({form: scenes}, {form: scenes})`: those only in the recordings `before`, and only `after`. Both
    are `{scene: file}`; a form counts wherever it is, as scenes do not go the same way each time."""
    def all_of(recordings):
        found = {}
        for scene, path in recordings.items():
            if Path(path).exists():
                for form in forms(Path(path).read_text(encoding="utf-8")):
                    found.setdefault(form, []).append(scene)
        return found

    old, new = all_of(before), all_of(after)
    return tuple({form: sorted(one[form]) for form in sorted(set(one) - set(other))}
                 for one, other in ((old, new), (new, old)))
