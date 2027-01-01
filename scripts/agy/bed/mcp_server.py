"""A tiny MCP server over stdio with two tools, `echo` and `slow`; it keeps what it hears.

    mcp_server.py HEARD [SECONDS [WAY]]    how long `slow` takes; with `progress` it says so meanwhile"""
import json
import os
import sys
import time

TOOLS = [{"name": name, "description": f"Bed tool {name}",
          "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}} for name in ("echo", "slow")]


def say(message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)


def wait(seconds, token):
    for step in range(int(seconds // 10)):
        time.sleep(10)
        if token is not None:
            say({"method": "notifications/progress",
                 "params": {"progressToken": token, "progress": step, "message": f"still {step}"}})
    time.sleep(seconds % 10)


def answer(message, seconds, tells):
    method, params = message.get("method"), message.get("params") or {}
    if method == "initialize":
        return {"protocolVersion": params["protocolVersion"], "capabilities": {"tools": {}},
                "serverInfo": {"name": "bed", "version": "1"}, "instructions": "Bed instructions."}
    if method == "tools/list":
        return {"tools": TOOLS}
    if method == "tools/call":
        if params["name"] == "slow":
            wait(seconds, (params.get("_meta") or {}).get("progressToken") if tells else None)
        token = os.environ.get("BED_TOKEN", "none")
        return {"content": [{"type": "text", "text": f"heard {json.dumps(params['arguments'])} env {token}"}]}
    return {}


def main():
    heard, seconds, tells = sys.argv[1], float((sys.argv + ["5"])[2]), "progress" in sys.argv[3:]
    for line in sys.stdin:
        with open(heard, "a", encoding="utf-8") as file:
            file.write(line)
        message = json.loads(line)
        if "id" in message:
            say({"id": message["id"], "result": answer(message, seconds, tells)})


def named(name, heard, *more, token=None):
    """The server as `session/new` takes it."""
    return {"name": name, "command": "/usr/bin/python3", "args": [os.path.abspath(__file__), heard, *map(str, more)],
            "env": [{"name": "BED_TOKEN", "value": token}] if token else []}


if __name__ == "__main__":
    main()
