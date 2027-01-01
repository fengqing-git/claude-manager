"""Which mode the conversation is in, written down where the hook of our plugin reads it: agy does
not tell a hook (`crates/cm-instance/src/builds/agy_guard.py`). And while it plans, no message goes
to agy without a look whether the hook is there: nobody else says so once it is not.

Sent after spoken.py, ahead of keeper.py, as one program. The file is there as long as the keeper
is; without one the hook goes by the words agy puts before the person's.
"""

import contextlib
import json
import os
import subprocess

SETS_MODE = "session/set_mode"
# What agy begins in, where the app did not say another yet.
USUAL_MODE = "default"
PLANS = "plan"
SAYS = "session/prompt"
# The app asks whether a plugin that was off is on again (`cm-chat`, `agy/ours.rs`).
LOOKS = "_claude-manager/look"
# `crates/cm-instance/src/agy/plugin.py`. A look takes a few hundredths of a second.
PLUGIN_PROGRAM = "/usr/local/libexec/cm/agy-plugin"
LOOK_LIMIT_S = 5
# What `cm-chat` knows them by (`agy/wire.rs`): the plugin is not in use, and nobody could tell just now.
UNGUARDED = {
    "code": -32099,
    "message": "Claude Manager's plugin is not active here, so nothing would keep plan mode from changing files. "
    "This message was not sent.",
}
UNSURE = {
    "code": -32098,
    "message": "Whether anything keeps plan mode from changing files could not be told in time. This message was "
    "not sent.",
}


def mode_file(chat):
    return os.path.join(BASE, "agy-modes", chat)


def forget_mode(chat):
    with contextlib.suppress(OSError):
        os.unlink(mode_file(chat))


def is_guarded(folder):
    """Whether agy goes by our plugin in this folder; None where that could not be told just now, as
    on a computer with too much to do."""
    quiet = {"stdin": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    try:
        looking = subprocess.Popen([PLUGIN_PROGRAM, "look", folder], stdout=subprocess.PIPE, **quiet)
    except FileNotFoundError:
        return False
    except OSError:
        return None
    # Or whoever takes the dead that nobody waits for would take this one.
    running_gits.add(looking.pid)
    try:
        said = looking.communicate(timeout=LOOK_LIMIT_S)[0].strip()
        return {b"on": True, b"off": False, b"hidden": False, b"missing": False}.get(said)
    except subprocess.TimeoutExpired:
        looking.kill()
        looking.communicate()
        return None
    finally:
        running_gits.discard(looking.pid)


class Mode:
    def __init__(self, chat):
        self.chat, self.mode = chat, USUAL_MODE

    def heard(self, line):
        """One of the app's lines, before agy has it: from then on it acts as it says."""
        if SETS_MODE.encode() not in line:
            return
        asked = parsed(line) or {}
        params = asked.get("params")
        if asked.get("method") != SETS_MODE or not isinstance(params, dict):
            return
        if isinstance(params.get("modeId"), str):
            self.mode = params["modeId"]
            self.write(params.get("sessionId"))

    def answered_here(self, line, folder):
        """What the app hears of a line that agy is not given; None for all that it is."""
        is_said = self.mode == PLANS and SAYS.encode() in line
        if not is_said and LOOKS.encode() not in line:
            return None
        asked = parsed(line) or {}
        method = asked.get("method")
        if method != LOOKS and (method != SAYS or not is_said):
            return None
        found = is_guarded(folder)
        if method == LOOKS:
            told = {"result": {"isOn": found}}
        elif found:
            return None
        else:
            told = {"error": UNSURE if found is None else UNGUARDED}
        return encode({"jsonrpc": "2.0", "id": asked.get("id"), **told})

    def write(self, session):
        path = mode_file(self.chat)
        try:
            os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
            with open(path + ".new", "w", encoding="utf-8") as file:
                json.dump({"session": session, "mode": self.mode}, file)
            os.replace(path + ".new", path)
        except OSError:
            # As on a full disk. The one before must not go on being believed.
            forget_mode(self.chat)
