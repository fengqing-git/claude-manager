"""The app's own plugin of agy: the folder as `crates/cm-instance/src/agy/plugin.rs` has it, written by the app's
program and with the app's hook. Behind it are a stand-in for the bridge, and the build guard as if every folder
were shared with a Mac where builds run."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys

from . import mcp_server, ours, start_server
from .scene import CONFIG, HOME, OUT, write

NAME = "claude-manager"
FOLDER = f"{CONFIG}/plugins/{NAME}"
#: Ids of chat hosts, as the app starts a program with one.
CHATS = ("0f4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b", "1f4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b")
MODEL_TABLE = "/bed/heavy-commands.json"
#: `cm-mcp connect SERVER`. A server whose id is in BED_REFUSES has nothing for this conversation.
BRIDGE = f"""#!/bin/sh
[ "$1" = connect ] || exit 64
case " $BED_REFUSES " in *" $2 "*) echo "these tools are not open to this conversation" >&2; exit 1 ;; esac
case "$2" in *:cm) program={os.path.abspath(start_server.__file__)} ;; *) program={os.path.abspath(mcp_server.__file__)} ;; esac
BED_TOKEN="$CM_CONVERSATION in $(pwd)" exec /usr/bin/python3 "$program" \\
    "{OUT}/heard-${{2##*:}}.jsonl" "${{BED_SECONDS:-1}}"
"""


def install(place="host"):
    """What a boot puts there."""
    code, _, why = ours.run(ours.files())
    if code:
        raise SystemExit(f"our files: {why}")
    write(f"{ours.LIBEXEC}/cm-mcp", BRIDGE)
    os.chmod(f"{ours.LIBEXEC}/cm-mcp", 0o755)
    guard = ours.text(ours.BUILDS / "guard.py").replace("/etc/cm/builds.json", f"{ours.LIBEXEC}/builds.json")
    write(f"{ours.LIBEXEC}/build-guard", guard.replace("\nif __name__ ==", "\nis_shared = lambda path: True\n\nif __name__ =="))
    write(f"{ours.LIBEXEC}/heavy-commands.json", Path(MODEL_TABLE).read_text(encoding="utf-8"))
    write(f"{ours.LIBEXEC}/builds.json", {"place": place, "host": "macos"})


def server(name):
    return {"command": f"{ours.LIBEXEC}/agy-mcp", "args": [f"builtin:{name}"], "timeoutSeconds": 100_000}


def contents(servers, approved=("mcp__host", "mcp__task", "mcp__cm"), place="host"):
    told = ("import runpy, sys; guard = runpy.run_path(sys.argv[1]);"
            "print(guard['tell']({}, {'place': sys.argv[2], 'host': 'macos'}, 'session', 'agy')"
            "['hookSpecificOutput']['additionalContext'], end='')")
    builds = subprocess.run([sys.executable, "-c", told, f"{ours.LIBEXEC}/build-guard", place], capture_output=True,
                            text=True, check=True).stdout
    rule = ours.text(ours.AGY / "plugin-rule.md").replace("{host}", "Mac").replace("{builds}", builds)
    hook = {"type": "command", "command": f"{ours.LIBEXEC}/agy-guard", "timeout": 15}
    return {
        "plugin.json": json.dumps({"name": NAME, "version": "0", "description": "Of the app."}),
        "mcp_config.json": json.dumps({"mcpServers": {name: server(name) for name in servers}}),
        "hooks.json": json.dumps({NAME: {"PreToolUse": [{"matcher": "*", "hooks": [hook]}]}}),
        "claude-manager.json": json.dumps({"approved": list(approved)}),
        "rules/claude-manager.md": rule,
        "README.md": ours.text(ours.AGY / "plugin-readme.md"),
    }


def put(servers=("host",), **more):
    """Writes the folder as the app does; what the program says."""
    done = subprocess.run([f"{ours.LIBEXEC}/agy-plugin", "write"], input=json.dumps(contents(servers, **more)),
                          capture_output=True, text=True)
    with open(f"{OUT}/put.txt", "a", encoding="utf-8") as file:
        file.write("config/plugins/claude-manager/plugin.json\n")
    return done.returncode, done.stdout.strip() or done.stderr.strip()


def look(folder):
    return subprocess.run([f"{ours.LIBEXEC}/agy-plugin", "look", folder], capture_output=True, text=True).stdout.strip()


def tell_mode(chat, conversation, mode):
    """What the relay writes down before agy hears of the mode."""
    write(f"{HOME}/.cache/cm/agy-modes/{chat}", json.dumps({"session": conversation, "mode": mode}))


def shown(chat):
    """The form in which the bridge says whose it is."""
    return re.sub(r"(.{8})(.{4})(.{4})(.{4})(.{12})", r"\1-\2-\3-\4-\5", chat)
