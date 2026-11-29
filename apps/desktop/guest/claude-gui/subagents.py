"""What each subagent of a past session ran on, for the chat view's tasks panel.

Sent with history.py, branch.py and bridge.py as one program, and uses history.py's helpers. CLI
2.1.317 and later keep a subagent's conversation in <session>/subagents/agent-<id>.jsonl, and every
reply there names its model and the effort it was asked with. Only that file is read, and only its
end; an Agent call's result says which subagent it started.
"""

import os
import re
import stat

AGENT_ID = re.compile(r"[0-9A-Za-z_-]{1,64}")
AGENT_TOOLS = ("Agent", "Task")
# A subagent's last request sits at the end of its file; past this, its model goes unsaid.
AGENT_TAIL_SCAN = 256 * 1024
MAX_AGENT_RUNS = 200
MAX_MODEL = 200
MAX_EFFORT = 40


def started_agent(record):
    """The subagent an Agent call's result names, when its id is safe to look up."""
    result = record.get("toolUseResult")
    agent = result.get("agentId") if isinstance(result, dict) else None
    return agent if isinstance(agent, str) and AGENT_ID.fullmatch(agent) else None


def open_agent_session(folder, key, agent):
    """A subagent's own file, <session>/subagents/agent-<id>.jsonl, with no link on the way there."""
    if not SESSION_ID.fullmatch(key) or not AGENT_ID.fullmatch(agent):
        raise ValueError("bad agent id")
    into = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY
    session_dir = os.open(os.path.join(folder, key), into)
    try:
        subagents = os.open("subagents", into, dir_fd=session_dir)
    finally:
        os.close(session_dir)
    try:
        descriptor = os.open(f"agent-{agent}.jsonl", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=subagents)
    finally:
        os.close(subagents)
    if not stat.S_ISREG(os.fstat(descriptor).st_mode):
        os.close(descriptor)
        raise ValueError("not a session file")
    return os.fdopen(descriptor, "rb")


def agent_run(folder, key, agent):
    """(model, effort) of the latest request a subagent's file kept; None when it kept none."""
    try:
        with open_agent_session(folder, key, agent) as file:
            size = os.fstat(file.fileno()).st_size
            file.seek(max(0, size - AGENT_TAIL_SCAN))
            lines = file.read(AGENT_TAIL_SCAN).split(b"\n")
    except (OSError, ValueError):
        return None
    for line in reversed(lines[1:] if size > AGENT_TAIL_SCAN else lines):
        record = parse_record(line) if b'"assistant"' in line else None
        if not record or record.get("type") != "assistant" or record.get("isApiErrorMessage"):
            continue
        message = record.get("message")
        model = message.get("model") if isinstance(message, dict) else None
        # A reply the CLI made up itself, such as an error, names no model that ran.
        if not isinstance(model, str) or not model.strip() or model == "<synthetic>":
            continue
        effort = record.get("effort")
        effort = one_line(effort, MAX_EFFORT) if isinstance(effort, str) else ""
        return one_line(model, MAX_MODEL), effort or None
    return None


def add_agent_runs(folder, key, items, agents):
    """Names the model each subagent ran on, newest first: those are the ones a long session keeps."""
    calls = [item for item in reversed(items) if item["k"] == "tool" and item["name"] in AGENT_TOOLS]
    for item in calls[:MAX_AGENT_RUNS]:
        agent = agents.get(item["id"])
        run = agent_run(folder, key, agent) if agent else None
        if run:
            item["agentModel"] = run[0]
            if run[1]:
                item["agentEffort"] = run[1]
