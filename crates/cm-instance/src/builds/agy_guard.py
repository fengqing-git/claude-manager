"""What Claude Manager has agy ask before a tool runs, in words agy takes (docs/agy.md).

agy runs `agy-guard` as a hook of our plugin, which hands this program the call on standard input.
Three things may come of it: while the conversation plans, what would change something is turned
away; a build that belongs on the computer is turned away as for the other agents, by the build
guard's own rules; and in a conversation of the app, a tool of ours that needs no asking is let
through without. What runs a command on another computer is asked about while the conversation plans,
though it only looks. A call turned away does not end the turn: the model hears why and goes on.

It goes after reading.py and looking.py, as one program. Ends with 0 and one JSON object, or, when
anything went wrong, with another number and nothing said: then `agy-guard` sees to it that a
conversation that plans still changes nothing.
"""

import importlib.machinery
import importlib.util
import json
import os
import re
import sys

LIBEXEC = "/usr/local/libexec/cm"
MAX_INPUT = 64 * 1024 * 1024
#: Where the relay of a conversation of the app says which mode it is in (guest/agy/modes.py).
MODES = ".cache/cm/agy-modes"
CHAT = re.compile(r"[0-9a-f]{32}\Z")
CONVERSATION = re.compile(r"[A-Za-z0-9_-]{1,64}\Z")
#: As a slash command in the person's words, which agy puts there itself while the mode is plan.
PLANS = re.compile(r"(^|\s)/plan(\s|$)")
OWN = "claude-manager_"
APPROVED = "claude-manager.json"

#: agy's own tools that a conversation that plans has: they look, or only say something. What one
#: of its subagents does is asked about here like its own.
HARMLESS = frozenset(
    ("ask_question", "define_subagent", "invoke_subagent", "list_resources", "manage_subagents", "read_file",
     "read_resource", "schedule", "search_web", "send_message", "update_steps")
)
#: Those it goes without, whatever they are told; and any that nobody here knows.
CHANGING = {
    "run_workflow": "a workflow script can change files",
    "swarm": "agents of a swarm work on their own",
    "generate_image": "it writes a picture",
}
WRITING = ("write_file", "edit_file")
#: Of our servers that can change something, what only looks.
LOOKING = {
    "cm-pages": frozenset(("list_pages",)),
    "cm-plugins": frozenset(
        ("dev_plugin_logs", "developer_application", "developer_me", "plugin_comments", "plugin_list",
         "plugin_listing", "plugin_ratings", "plugin_stats", "plugin_status")
    ),
    "host": frozenset(
        ("apps", "build_queue", "displays", "job_list", "job_read", "screenshot", "status", "ui_find",
         "ui_tree", "wait_for", "windows")
    ),
    "ssh": frozenset(("forward_list", "job_list", "job_read", "servers", "transfer_wait")),
}
RUNNING = ("run", "job_start")
#: What may be said beside the command. `env` as well, where it only changes how programs speak.
BESIDE = frozenset(("command", "cwd", "detached", "pty", "server", "stdin", "timeout_ms"))
GO_ON = (
    " Keep to reading and searching, and write down what you would change in the implementation plan. It is "
    "carried out once the person agrees and the conversation leaves plan mode."
)


def main():
    said = json.loads(sys.stdin.buffer.read(MAX_INPUT))
    called = said["toolCall"]
    name, args = called["name"], called.get("args") or {}
    chat = the_chat(said)
    answer, plans = {}, is_planning(said, chat)
    if plans:
        why = why_not_while_planning(said, name, args)
        if why is not None:
            answer = turned_away(f"Not done: this conversation is in plan mode, and {why}.{GO_ON}")
    if not answer and name == "run_command":
        reason = why_not_here(text(args, "CommandLine"), said.get("cwd"))
        if reason is not None:
            answer = turned_away(reason)
    if not answer and chat is not None and name == "call_mcp_tool" and is_approved(args, plans):
        answer = {"decision": "auto_approve"}
    sys.stdout.write(json.dumps(answer))
    return 0


def turned_away(reason):
    return {"decision": "deny", "reason": reason}


# --- Which conversation it is, and whether it plans. ---


def root_of(said):
    """The conversation people have open: a subagent's calls are of the one it works for."""
    found = said.get("rootConversationId") or said.get("conversationId")
    return found if isinstance(found, str) and CONVERSATION.match(found) else None


def the_chat(said):
    """What the relay wrote down, where this is the conversation of the app it stands for. An `agy`
    somebody starts from a command of it has the same variable, and is another conversation."""
    chat = os.environ.get("CM_AGY_CHAT", "")
    if not CHAT.match(chat):
        return None
    try:
        with open(os.path.join(os.path.expanduser("~"), MODES, chat), encoding="utf-8") as file:
            known = json.load(file)
    except (OSError, ValueError):
        return None
    root = root_of(said)
    return known if isinstance(known, dict) and root is not None and known.get("session") == root else None


def is_planning(said, chat):
    if chat is not None:
        return chat.get("mode") == "plan"
    # In a terminal, or before the relay wrote anything: agy names no mode, but the person's words
    # begin with the command that it stands for. A subagent has none of these words; the
    # conversation it works for noted them down here before it could start one.
    root, own = root_of(said), said.get("conversationId")
    words = said.get("lastUserInput")
    words = words if isinstance(words, str) else ""
    if own == root:
        plans = PLANS.search(words) is not None
        note(root, plans)
        return plans
    return PLANS.search(words) is not None or is_noted(root)


def note_of(root):
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    return os.path.join(runtime, "cm-agy-plans", root) if runtime and root else None


def is_noted(root):
    path = note_of(root)
    return path is not None and os.path.exists(path)


def note(root, plans):
    path = note_of(root)
    if path is None or plans == os.path.exists(path):
        return
    if plans:
        os.makedirs(os.path.dirname(path), 0o700, exist_ok=True)
        with open(path, "w", encoding="utf-8"):
            pass
    else:
        os.unlink(path)


# --- What would change something. ---


def why_not_while_planning(said, name, args):
    """None for what may be done."""
    if name == "run_command":
        return why_not_run(args, "CommandLine")
    if name in WRITING:
        if is_agys_own(text(args, "Path"), said):
            return None
        return "no file is changed in it but agy's own plan and notes"
    if name == "manage_task":
        is_known = args.get("Action") in ("list", "status", "kill")
        return None if is_known else "what a running command is told can change something"
    if name == "invoke_subagent" and has_own_workspace(args):
        return "a subagent with a workspace of its own makes a branch and a folder that stay; leave out `Workspace`"
    if name == "call_mcp_tool":
        return why_not_ours(text(args, "ServerName"), text(args, "ToolName"), args.get("Arguments"))
    return None if name in HARMLESS else CHANGING.get(name, f"`{name}` is not known only to look")


def why_not_ours(server, tool, arguments):
    """Of the servers of others nothing is known: agy asks the person about these as always."""
    ours = server[len(OWN):] if server.startswith(OWN) else None
    if ours not in LOOKING or tool in LOOKING[ours]:
        return None
    if tool in RUNNING:
        return why_not_run(arguments, "command", is_elsewhere=True)
    return f"`{tool}` can change something there"


def why_not_run(args, field, is_elsewhere=False):
    line = text(args, field)
    if not line:
        return "it has no command that is understood"
    if is_elsewhere:
        env = args.get("env") or {}
        if set(args) - BESIDE - {"env"} or not isinstance(env, dict) or not all(map(HARMLESS_NAME.match, env)):
            return "it is told something beside the command that is not looked into"
    why = why_it_changes(line, is_elsewhere)
    return why and f"this command is not known only to look: {why}"


def has_own_workspace(args):
    """Wherever it is said, as several may be started at once."""
    if isinstance(args, list):
        return any(map(has_own_workspace, args))
    if not isinstance(args, dict):
        return False
    return any(
        value not in (None, "", "inherit") if name.lower() == "workspace" else has_own_workspace(value)
        for name, value in args.items()
    )


def is_agys_own(path, said):
    """In a folder agy keeps for the conversation, where its plans go."""
    if not path.startswith("/"):
        return False
    path = os.path.realpath(path)
    brain = os.path.realpath(os.path.expanduser("~/.gemini/antigravity-cli/brain"))
    ids = {said.get("conversationId"), said.get("rootConversationId")}
    return any(isinstance(one, str) and CONVERSATION.match(one) and path.startswith(f"{brain}/{one}/") for one in ids)


def text(of, field):
    found = of.get(field) if isinstance(of, dict) else None
    return found if isinstance(found, str) else ""


# --- What needs no asking. ---


def is_approved(args, plans):
    """By the rules Claude's conversations have (`mcp__host`, `mcp__cm-plugins__developer_me`), which
    the app left beside our servers. What the person forbade, or wants to be asked about, agy still
    goes by."""
    server, tool = text(args, "ServerName"), text(args, "ToolName")
    if not server.startswith(OWN) or (plans and tool in RUNNING):
        return False
    try:
        with open(os.path.join(os.environ["PLUGIN_ROOT"], APPROVED), encoding="utf-8") as file:
            rules = json.load(file)["approved"]
    except (OSError, ValueError, KeyError, TypeError):
        return False
    whole = f"mcp__{server[len(OWN):]}"
    return isinstance(rules, list) and (whole in rules or f"{whole}__{tool}" in rules)


def why_not_here(command, cwd):
    """As the build guard turns a command away for the other agents; it never fails one."""
    try:
        loader = importlib.machinery.SourceFileLoader("build_guard", f"{LIBEXEC}/build-guard")
        guard = importlib.util.module_from_spec(importlib.util.spec_from_loader("build_guard", loader))
        loader.exec_module(guard)
        return guard.agy_refusal(command, cwd)
    except Exception:
        return None


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    try:
        sys.exit(main())
    except Exception as error:
        # Its kind alone: what was called may have a secret in it.
        print(type(error).__name__, file=sys.stderr)
        sys.exit(1)
