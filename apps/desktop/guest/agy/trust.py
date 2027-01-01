"""Whether the person said that agy may work in a folder.

Sent after masks.py, ahead of processes.py, as one program. `agy acp` asks nobody: it runs the
hooks and the servers that somebody wrote into the folder as soon as a conversation opens there. So
this comes before the program is started. The answer is kept where agy itself keeps it, in the
person's settings, and `agy` in a terminal does not ask again.
"""

import contextlib
import json
import os
import subprocess

SETTINGS = "~/.gemini/antigravity-cli/settings.json"
# The app's own, which changes one of them and leaves the others as they are.
SETTINGS_PROGRAM = "/usr/local/libexec/cm/agy-settings"
SETTINGS_TIMEOUT_S = 20
FOLDERS = "trustedWorkspaces"
WORKTREES = "/.claude/worktrees/"


class SettingsBroken(Exception):
    """agy's settings cannot be read or written; it says what the settings program said."""


def trusted_folders():
    try:
        with open(os.path.expanduser(SETTINGS), encoding="utf-8-sig") as file:
            folders = json.load(file).get(FOLDERS)
    except (OSError, ValueError, RecursionError, AttributeError):
        # What is wrong with them is said by whoever writes them, or by the launcher.
        return []
    return [one for one in folders if isinstance(one, str)] if isinstance(folders, list) else []


def project_of(folder):
    """The project whose worktree the app made there; any other folder is one of its own."""
    folder = os.path.normpath(folder)
    return folder[: folder.index(WORKTREES)] if WORKTREES in folder else folder


def folder_to_trust(init):
    """The folder with all that the program would run. A new worktree has the whole repository in
    it, however far below its root the tab is."""
    if isinstance(init.get("worktree"), dict):
        # Without a repository there will be no worktree, and no program.
        with contextlib.suppress(NoGit):
            repository = find_repository(init["cwd"])
            if repository is not None:
                return repository.root
    works_in = init.get("worksIn")
    return project_of(works_in if isinstance(works_in, str) else init["cwd"])


def is_trusted(folder):
    """As agy has it, a folder stands for itself alone, not for those below. Only the worktrees the
    app makes in it are the same project."""
    asked = {os.path.normpath(folder), os.path.realpath(folder)}
    asked |= {project_of(one) for one in asked}
    known = {place for one in trusted_folders() for place in (os.path.normpath(one), os.path.realpath(one))}
    return not known.isdisjoint(asked)


def trust(folder):
    changes = json.dumps({FOLDERS: [*trusted_folders(), folder]}).encode()
    try:
        done = subprocess.run(
            [SETTINGS_PROGRAM, "change"], input=changes, capture_output=True, timeout=SETTINGS_TIMEOUT_S, check=False
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise SettingsBroken(type(error).__name__) from None
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip().splitlines()
        raise SettingsBroken(said[-1] if said else f"exit {done.returncode}")
