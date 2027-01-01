#!/usr/bin/env python3
"""Stands in for our launcher and Google's program in the tests: a line of JSON each way, and it does
what it is asked to."""

import base64
import json
import os
import signal
import subprocess
import sys
import time

DAEMON = "import os,time\nif os.fork(): os._exit(0)\nos.setsid()\nif os.fork(): os._exit(0)\ntime.sleep(%s)"


def say(message):
    os.write(1, (json.dumps(message, ensure_ascii=False) + "\n").encode())


def write_all(data):
    view = memoryview(data)
    while view:
        view = view[os.write(1, view) :]


def write_down(path, words, **row):
    with open(path, "a", encoding="utf-8") as file:
        now = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        file.write(json.dumps({**row, "created_at": now, "content": words}) + "\n")


def said_by_person(words):
    update = {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": words}}
    say({"method": "session/update", "params": {"update": update}})


def prompt(ask, blocks, record, seconds=0, calls=False, leaves=False, plans=False, is_stopped=False, is_unread=False, is_said_back=False, hook=None, **_):
    """A turn, as agy keeps its record of it: what it cannot write there it leaves out, and of a long
    message the middle. One that `leaves` a command behind is not answered, one that `is_stopped` at
    once never gets there, one that `is_unread` not yet, and one that `is_said_back` is told as well.
    A `hook` of the person's says that too."""
    if is_unread:
        return
    if is_stopped:
        say({"id": ask["id"], "result": {"stopReason": "cancelled"}})
        return
    words = "".join(block.get("text", "") for block in blocks)
    if plans and not words.startswith("/"):
        words = f"/plan {words.strip()}".rstrip()
    words = "".join("\ufffd" if "\ud800" <= one < "\ue000" else one for one in words if one >= " " or one in "\t\r\n")
    if is_said_back:
        said_by_person(words)
    said = f"<USER_REQUEST>\n{words}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nIt is noon.\n</ADDITIONAL_METADATA>".encode()
    if len(said) > 4096:
        said = said[:2048] + b"\n<truncated>\n" + said[-2048:]
    write_down(record, said.decode("utf-8", "replace"), type="USER_INPUT")
    if hook is not None:
        said_by_person(hook)
        write_down(record, f"<USER_REQUEST>\n{hook}\n</USER_REQUEST>", type="USER_INPUT")
    if calls:
        write_down(record, "", type="PLANNER_RESPONSE", tool_calls=[{}])
    time.sleep(seconds)
    write_down(record, "done", type="PLANNER_RESPONSE")
    say({"method": "session/update"} if leaves else {"id": ask["id"], "result": {"stopReason": "end_turn"}})


def do(ask):
    method, params = ask.get("method"), ask.get("params") or {}
    answer = {"jsonrpc": "2.0", "id": ask.get("id"), "result": params}
    if method == "many":
        for index in range(params["count"]):
            write_all(json.dumps({"index": index, "text": "x" * params["size"]}).encode() + b"\n")
    elif method == "raw":
        write_all(base64.b64decode(params["data"]))
    elif method == "env":
        answer["result"] = {name: os.environ.get(name) for name in params["names"]} | {"cwd": os.getcwd()}
    elif method == "commands":
        # As agy's own, one that left its group, and one that has no parent any more.
        seconds = str(params["seconds"])
        quiet = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL}
        subprocess.Popen(["sleep", seconds], **quiet)
        subprocess.Popen(["sleep", seconds], start_new_session=True, **quiet)
        subprocess.Popen([sys.executable, "-c", DAEMON % seconds], **quiet).wait()
        # One that does not go when it is told to.
        subprocess.Popen(["sh", "-c", f"trap '' TERM; sleep {seconds}; :"], start_new_session=True, **quiet)
        time.sleep(0.2)
    elif method == "deaf":
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        say(answer)
        while True:
            time.sleep(1)
    elif method == "die":
        os.write(1, params.get("half", "").encode())
        os.write(2, params.get("said", "").encode())
        os._exit(params["code"])
    elif method == "session/set_mode":
        # What the hook of our plugin would read by now.
        path = os.path.expanduser(f"~/.cache/cm/agy-modes/{os.environ['CM_AGY_CHAT']}")
        answer["result"] = {}
        if os.path.exists(path):
            with open(path, encoding="utf-8") as file:
                answer["result"] = json.load(file)
    elif method == "sleep":
        time.sleep(params["seconds"])
    elif method == "session/load":
        for words in params.get("past", ()):
            said_by_person(words)
    elif method == "session/prompt":
        return prompt(ask, params["prompt"], **params)
    say(answer)


def main():
    assert sys.argv[1:] == ["acp"]
    for name in ("FAKE_AGY_SAYS", "FAKE_AGY_ENDS"):
        if name == "FAKE_AGY_SAYS":
            os.write(2, os.environ.get(name, "").encode())
        elif name in os.environ:
            sys.exit(int(os.environ[name]))
    for line in sys.stdin.buffer:
        do(json.loads(line))


if __name__ == "__main__":
    main()
