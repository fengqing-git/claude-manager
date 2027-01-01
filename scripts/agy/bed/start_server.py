"""The server of our own tools for sub-sessions, as far as agy sees it: an answer to a start ends in a line that says
what came of it, and one that was refused is an error.

    start_server.py HEARD    it is asked whether to refuse by the title; it takes BED_START_SECONDS"""
import json
import os
import time

try:
    import mcp_server
except ImportError:
    from . import mcp_server

OUTCOME = "claude-manager/outcome "
any_answer = mcp_server.answer


def answer(message, seconds, tells):
    method, params = message.get("method"), message.get("params") or {}
    if method == "tools/list":
        kind = {"type": "string"}
        return {"tools": [{"name": "start_session", "description": "Starts one.",
                           "inputSchema": {"type": "object", "properties": {"title": kind, "prompt": kind}}}]}
    if method != "tools/call":
        return any_answer(message, seconds, tells)
    time.sleep(float(os.environ.get("BED_START_SECONDS", "0")))
    is_refused = params["arguments"]["title"] == "No"
    said = {"kind": "subSession", "isStarted": not is_refused} | ({"refusal": "signedOut"} if is_refused else {})
    words = f"What came of it.\nIn two lines.\n\n{OUTCOME}{json.dumps(said, separators=(',', ':'))}"
    return {"content": [{"type": "text", "text": words}], "isError": is_refused}


def named(name, heard):
    """The server as `session/new` takes it."""
    return {"name": name, "command": "/usr/bin/python3", "args": [os.path.abspath(__file__), heard], "env": []}


if __name__ == "__main__":
    mcp_server.answer = answer
    mcp_server.main()
