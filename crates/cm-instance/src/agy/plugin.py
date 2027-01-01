"""The app's own plugin of agy, the folder `~/.gemini/config/plugins/claude-manager`. Run as the
account's user.

  agy-plugin write          a JSON object on standard input, of names and texts: from now on the folder
                            holds these files and nothing else. Whatever goes wrong, agy finds the
                            whole folder of before or the whole new one, never a half. Ends with 73
                            when something else is in its place, which stays as it is; the reason is
                            on standard error, and never has anything of the files in it.
  agy-plugin look [FOLDER]  says whether agy goes by it in a conversation that works in FOLDER:
                            `on`, `off` (the person turned it off, or another plugin of theirs is in
                            its way), `hidden` (the same of a project on the way to FOLDER) or
                            `missing`, also when it is not as we wrote it

A tool or a hook that agy does not go by is never missed: nobody says a word, and a conversation that
plans changes files. agy reads its settings anew for each turn, and more freely than JSON is written:
what cannot be told for sure is said not to be on. The scene `hidden` has all the ways that are known."""

import json
import os
import re
import secrets
import shutil
import sys

NAME = "claude-manager"
GEMINI = ".gemini"
WAY = (GEMINI, "config", "plugins")
#: By this file the folder is known to be ours.
OURS = "claude-manager.json"
#: What is being written, beside `plugins`: agy looks at none of that.
UNFINISHED = ".claude-manager-"
#: What our hook runs, beside this program.
GUARD = "agy-guard"
#: Where a project has its own settings for agy.
PROJECTS = (".agents", ".agent", "_agents", "_agent")
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"', re.S)
BARE = re.compile(r"\\(.)", re.S)
ESCAPED = re.compile(r"\\u([0-9a-fA-F]{4})")
IN_THE_WAY = 73
MAX_INPUT = 16 * 1024 * 1024
MAX_SETTINGS = 4 * 1024 * 1024
AT_FDCWD, RENAME_EXCHANGE = -100, 2


class InTheWay(Exception):
    pass


def place_of(home):
    return os.path.join(home, *WAY, NAME)


def is_ours(place):
    """One of ours, or an empty folder, which is nobody's."""
    if os.path.islink(place) or not os.path.isdir(place):
        return False
    return os.path.isfile(os.path.join(place, OURS)) or not os.listdir(place)


# --- Writing it. ---


def write(home, files):
    """Whether anything was changed."""
    config = parents(home)
    place = place_of(home)
    for left in os.listdir(config):
        if left.startswith(UNFINISHED):
            remove(os.path.join(config, left))
    if os.path.lexists(place):
        if not is_ours(place):
            raise InTheWay(f"~/{'/'.join(WAY)}/{NAME} is somebody else's")
        if contents(place) == files:
            return False
    staged = os.path.join(config, UNFINISHED + secrets.token_hex(6))
    try:
        fill(staged, files)
        put(staged, place)
    finally:
        remove(staged)
    sync(os.path.dirname(place))
    return True


def parents(home):
    """Makes the folders on the way, for the person alone; their `config`. A link leads to the
    folder of another Linux or of the computer, which would then have our plugin too."""
    path = home
    for name in WAY:
        path = os.path.join(path, name)
        if os.path.islink(path):
            raise InTheWay(f"~/{os.path.relpath(path, home)} leads to another folder")
        if not os.path.isdir(path):
            os.mkdir(path, 0o700)
    return os.path.dirname(path)


def contents(place):
    """What is in the folder now, as `files` has it; None for what we never write there."""
    found = {}
    for folder, _, names in os.walk(place):
        if folder != place and not names:
            return None
        for name in names:
            path = os.path.join(folder, name)
            if os.path.islink(path) or os.stat(path).st_mode & 0o777 != 0o600:
                return None
            with open(path, encoding="utf-8", errors="surrogateescape", newline="") as file:
                found[os.path.relpath(path, place)] = file.read(MAX_INPUT)
    return found


def fill(folder, files):
    os.mkdir(folder, 0o700)
    for name, text in files.items():
        path = os.path.join(folder, name)
        os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        with open(descriptor, "w", encoding="utf-8", newline="") as file:
            file.write(text)
            file.flush()
            os.fsync(descriptor)
    for inner, _, _ in os.walk(folder):
        sync(inner)


def put(staged, place):
    if not os.path.lexists(place):
        os.rename(staged, place)
    elif not exchange(staged, place):
        # For a moment there is none at all, which agy takes as well.
        old = staged + ".old"
        os.rename(place, old)
        try:
            os.rename(staged, place)
        except OSError:
            os.rename(old, place)
            raise
        remove(old)


def exchange(one, other):
    """Swaps two folders in one step, where the system can."""
    import ctypes

    try:
        swap = ctypes.CDLL(None, use_errno=True).renameat2
    except (OSError, AttributeError):
        return False
    return swap(AT_FDCWD, os.fsencode(one), AT_FDCWD, os.fsencode(other), RENAME_EXCHANGE) == 0


def remove(folder):
    shutil.rmtree(folder, ignore_errors=True)


def sync(folder):
    descriptor = os.open(folder, os.O_RDONLY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


# --- Whether agy goes by it. ---


class Unclear(Exception):
    """A file is there, and what it says cannot be told."""


def look(home, folder):
    place = place_of(home)
    if not is_ours(place) or not has_hook(place):
        return "missing"
    config = os.path.join(home, GEMINI, "config")
    if is_turned_off(os.path.join(config, "config.json")) or keeps_out(config, own=place):
        return "off"
    path = os.path.abspath(folder) if folder else home
    while True:
        if any(keeps_out(os.path.join(path, name)) for name in PROJECTS):
            return "hidden"
        above = os.path.dirname(path)
        if above == path:
            return "on"
        path = above


def has_hook(place):
    """As `write` left it, as far as the hook goes, with something to run."""
    hook = parsed(words_of(os.path.join(place, "hooks.json")))
    own = at(hook, NAME)
    guard = os.path.join(os.path.dirname(os.path.abspath(__file__)), GUARD)
    return (
        os.path.isfile(os.path.join(place, OURS))
        and isinstance(own, dict)
        and f"/{GUARD}" in json.dumps(own.get("PreToolUse"))
        and not is_off(own)
        and named(os.path.join(place, "plugin.json"))
        and os.access(guard, os.X_OK)
    )


def is_turned_off(path):
    """As `agy plugin disable` writes it down."""
    words = words_of(path)
    settings = parsed(words)
    if settings is None:
        return speaks_of_us(words)
    return at(settings, "plugins", NAME, "enabled") is False


def keeps_out(folder, own=None):
    """Whether the settings in `folder` keep agy from our plugin or its hook. `own`: our plugin
    itself, where that is among those of `folder`."""
    if not os.path.isdir(folder):
        return False
    try:
        return turns_hook_off(os.path.join(folder, "hooks.json")) or any(
            is_in_the_way(plugin) for plugin in plugins_of(folder) if own is None or not is_same(plugin, own)
        )
    except Unclear:
        return True


def is_same(one, other):
    return os.path.realpath(one) == os.path.realpath(other)


def turns_hook_off(path):
    words = words_of(path)
    hooks = parsed(words)
    # agy goes by nothing of a file it cannot read, but it may read this one.
    return speaks_of_us(words) if hooks is None else is_off(at(hooks, NAME))


def is_off(hook):
    return isinstance(hook, dict) and any(key.lower() == "enabled" and on is False for key, on in hook.items())


def plugins_of(folder):
    """Each that agy may find by these settings. `plugins.json` names folders with more of them, and
    plugins to leave out."""
    inner = os.path.join(folder, "plugins")
    yield from (os.path.join(inner, name) for name in names_in(inner))
    words = words_of(os.path.join(folder, "plugins.json"))
    if speaks_of_us(words):
        raise Unclear
    for told in map(unescaped, filter(None, STRING.findall(words))):
        for base in (folder, os.path.dirname(folder)):
            # As agy does, before it looks what is there: a folder on the way may be missing.
            path = os.path.normpath(os.path.join(base, os.path.expanduser(told)))
            if os.path.basename(path) == "plugin.json":
                path = os.path.dirname(path)
            if os.path.isdir(path):
                yield path
                yield from (os.path.join(path, name) for name in names_in(path))


def unescaped(told):
    r"""With `\/` and its like read; `words_of` read the ones with numbers."""
    return BARE.sub(lambda found: found[1], told)


def is_in_the_way(plugin):
    """Of two plugins of one name agy takes the first it finds; and any may turn a hook off."""
    if not os.path.isdir(plugin):
        return False
    return (
        os.path.basename(plugin) == NAME
        or named(os.path.join(plugin, "plugin.json"))
        or turns_hook_off(os.path.join(plugin, "hooks.json"))
    )


def named(path):
    """Whether this plugin has our name."""
    words = words_of(path)
    manifest = parsed(words)
    return speaks_of_us(words) if manifest is None else at(manifest, "name") == NAME


def names_in(folder):
    try:
        return os.listdir(folder)
    except (FileNotFoundError, NotADirectoryError):
        return []
    except OSError as error:
        raise Unclear from error


def words_of(path):
    """What is in the file, with its escapes read; nothing where there is none."""
    try:
        with open(path, "rb") as file:
            data = file.read(MAX_SETTINGS + 1)
    except (FileNotFoundError, NotADirectoryError):
        return ""
    except OSError as error:
        raise Unclear from error
    if len(data) > MAX_SETTINGS:
        raise Unclear
    words = data.replace(b"\0", b"").decode("utf-8-sig", "replace")
    return ESCAPED.sub(lambda found: chr(int(found[1], 16)), words)


def speaks_of_us(words):
    return NAME in words.lower()


def parsed(words):
    """None for what is not JSON to the letter."""
    try:
        return json.loads(words)
    except (ValueError, RecursionError):
        return None


def at(value, *keys):
    for key in keys:
        value = value.get(key) if isinstance(value, dict) else None
    return value


def main(argv):
    home = os.path.expanduser("~")
    if argv[1:2] == ["look"]:
        try:
            print(look(home, argv[2] if len(argv) > 2 else ""))
        except Unclear:
            print("off")
        return 0
    if argv[1:] != ["write"]:
        print("write or look", file=sys.stderr)
        return 64
    files = json.loads(sys.stdin.buffer.read(MAX_INPUT))
    if OURS not in files or not all(is_name(name) and isinstance(text, str) for name, text in files.items()):
        print("these are not the files of the plugin", file=sys.stderr)
        return 64
    try:
        print("written" if write(home, files) else "same")
    except InTheWay as error:
        print(error, file=sys.stderr)
        return IN_THE_WAY
    except OSError as error:
        print(f"cannot write agy's plugin: {error.strerror}", file=sys.stderr)
        return 1
    return 0


def is_name(name):
    parts = name.split("/")
    return all(part and not part.startswith(".") and "\0" not in part for part in parts)


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    sys.exit(main(sys.argv))
