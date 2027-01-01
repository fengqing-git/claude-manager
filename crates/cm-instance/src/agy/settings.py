"""The person's own settings of agy, `~/.gemini/antigravity-cli/settings.json`: whether agy can read
them, and a change of a few of them. All else in there stays as it is.

  agy-settings check     ends with 78 when agy cannot read them, or drops the person's rules about
                         what it may do for one that is written wrong; the reason is on standard error
  agy-settings change    a JSON object on standard input: these keys get these values, and those
                         with null go; ends with 78 as well, and has changed nothing then
  agy-settings provider  says `gemini` when agy signs in with a key, and nothing otherwise

agy takes strict JSON alone. Where it cannot read the file, `agy acp` says nothing and goes on with
no settings at all; and with no rules at all, those that forbid included, where one list of them is
none."""

import json
import os
import sys
import tempfile

PLACE = ".gemini/antigravity-cli/settings.json"
UNREADABLE = 78
# Far more than anybody writes there.
LIMIT = 4 * 1024 * 1024


class Unreadable(Exception):
    pass


def refuse(word):
    raise ValueError(f"{word} is not JSON")


def read(path):
    """The settings; `None` without a file."""
    try:
        with open(path, "rb") as file:
            data = file.read(LIMIT + 1)
    except FileNotFoundError:
        return None
    except OSError as error:
        raise Unreadable(error.strerror) from None
    if len(data) > LIMIT:
        raise Unreadable("it is too large")
    if not data.strip():
        raise Unreadable("it is empty")
    try:
        settings = json.loads(data.decode("utf-8-sig"), parse_constant=refuse)
    except UnicodeDecodeError:
        raise Unreadable("it is not UTF-8") from None
    except json.JSONDecodeError as error:
        raise Unreadable(f"line {error.lineno}, column {error.colno}: {error.msg}") from None
    except (ValueError, RecursionError) as error:
        raise Unreadable(str(error)) from None
    if not isinstance(settings, dict):
        raise Unreadable("it is not a JSON object")
    # The one that decides how agy signs in.
    if not isinstance(settings.get("modelProvider") or "", str):
        raise Unreadable("modelProvider is not a text")
    return settings


def check_rules(settings):
    rules = settings.get("permissions")
    if rules is None:
        return
    if not isinstance(rules, dict):
        raise Unreadable("permissions is not a JSON object, so none of the rules counts")
    for name, listed in rules.items():
        # agy takes these three in capitals as well, unlike the names around them.
        if name.casefold() in ("allow", "ask", "deny") and listed is not None and not (
                isinstance(listed, list) and all(rule is None or isinstance(rule, str) for rule in listed)):
            raise Unreadable(f"permissions.{name} is not a list of texts, so none of the rules counts")


def write(path, settings):
    folder = os.path.dirname(path)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    text = json.dumps(settings, indent=2, ensure_ascii=False, allow_nan=False)
    try:
        data = text.encode()
    except UnicodeEncodeError:
        data = json.dumps(settings, indent=2, allow_nan=False).encode()
    # Only the person reads it, as agy has it too.
    handle, unfinished = tempfile.mkstemp(prefix=".settings.json.cm-", dir=folder)
    try:
        with os.fdopen(handle, "wb") as file:
            file.write(data + b"\n")
            file.flush()
            os.fsync(file.fileno())
        os.replace(unfinished, path)
    except BaseException:
        os.unlink(unfinished)
        raise


def change(path, changes):
    try:
        found = read(path)
    except Unreadable:
        # In an empty one, as a power cut leaves it, there is nothing to lose.
        if os.path.getsize(path):
            raise
        found = None
    settings = dict(found or {})
    for name, value in changes.items():
        if value is None:
            settings.pop(name, None)
        else:
            settings[name] = value
    if settings != (found or {}):
        write(path, settings)


def main():
    # Where a link leads, as with settings that are kept elsewhere.
    path = os.path.realpath(os.path.join(os.path.expanduser("~"), PLACE))
    try:
        if sys.argv[1:] == ["check"]:
            check_rules(read(path) or {})
        elif sys.argv[1:] == ["change"]:
            change(path, json.load(sys.stdin))
        elif sys.argv[1:] == ["provider"]:
            print((read(path) or {}).get("modelProvider") or "")
        else:
            sys.exit(__doc__)
    except Unreadable as problem:
        print(f"agy cannot read {path}: {problem}", file=sys.stderr)
        return UNREADABLE
    except OSError as error:
        print(f"cannot write {path}: {error.strerror}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
