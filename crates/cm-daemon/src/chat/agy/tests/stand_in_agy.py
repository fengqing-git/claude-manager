#!/usr/bin/env python3
"""Stands in for `agy acp` behind the real relay (`real.rs`). It keeps what was said in its home, as
the official one does, and a sign-in, time and again for as long as it runs. `count N` says N words
one after the other, `behind S` leaves a command that waits S seconds, `work S` waits so long for
one; anything else is said back."""

import json
import os
import subprocess
import sys
import threading
import time
import uuid

CLI = os.path.join(os.environ["HOME"], ".gemini/antigravity-cli")
FOLDER = os.path.join(CLI, "conversations")
session, past, steps = None, [], 0
is_stopped = threading.Event()
turn = None


def say(message):
    os.write(1, (json.dumps(message) + "\n").encode())


def update(told):
    say({"method": "session/update", "params": {"sessionId": session, "update": told}})


def piece(kind, words):
    return {"sessionUpdate": kind, "content": {"type": "text", "text": words}}


def opened():
    return {
        "sessionId": session,
        "models": {"availableModels": [{"modelId": "gemini-4-neon-high"}]},
        "modes": {"currentModeId": "default"},
        "configOptions": [{"id": "mode", "currentValue": "default"}],
    }


def write_down(kind, words, **more):
    folder = os.path.join(CLI, "brain", session, ".system_generated/logs")
    os.makedirs(folder, exist_ok=True)
    now = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    with open(os.path.join(folder, "transcript.jsonl"), "a", encoding="utf-8") as file:
        file.write(json.dumps({"type": kind, "created_at": now, "content": words, **more}) + "\n")


def work(seconds):
    call = {"toolCallId": f"call-{steps}", "name": "run_command", "title": "make", "kind": "execute"}
    call["rawInput"] = {"CommandLine": "make"}
    update(call | {"sessionUpdate": "tool_call", "status": "in_progress"})
    write_down("PLANNER_RESPONSE", "", tool_calls=[call])
    time.sleep(seconds)
    update({"sessionUpdate": "tool_call_update", "toolCallId": call["toolCallId"], "status": "completed"})


def reply(number, words, seconds):
    global steps
    steps += 1
    if seconds is not None:
        work(seconds)
    said = []
    for word in words:
        if is_stopped.is_set():
            break
        said.append(word)
        update(piece("agent_message_chunk", word) | {"messageId": f"step-{steps}"})
        time.sleep(0.002)
    past.append(piece("agent_message_chunk", "".join(said)) | {"messageId": f"step-{steps}"})
    with open(os.path.join(FOLDER, session), "w", encoding="utf-8") as file:
        json.dump(past, file)
    write_down("PLANNER_RESPONSE", "".join(said))
    usage = {"inputTokens": 1, "outputTokens": 1, "totalTokens": 2}
    count = {"sessionUpdate": "usage_update", "used": 2, "size": 1000}
    update(count | {"_meta": {"antigravity": {"turnUsage": usage}}})
    reason = "cancelled" if is_stopped.is_set() else "end_turn"
    say({"id": number, "result": {"stopReason": reason, "usage": usage}})


def prompt(number, params):
    global turn
    text = " ".join(block.get("text", "") for block in params["prompt"])
    past.append(piece("user_message_chunk", text))
    write_down("USER_INPUT", f"<USER_REQUEST>\n{text}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>")
    kind, _, rest = text.partition(" ")
    words, seconds = [f"You said: {text}"], None
    if kind == "count":
        words = [f"{index} " for index in range(int(rest))]
    elif kind == "behind":
        subprocess.Popen(["sleep", rest], start_new_session=True, stdout=subprocess.DEVNULL)
        words = ["It runs."]
    elif kind == "work":
        words, seconds = ["It is made."], float(rest)
    is_stopped.clear()
    turn = threading.Thread(target=reply, args=(number, words, seconds), daemon=True)
    turn.start()


def keep_sign_in():
    while True:
        with open(os.path.join(os.environ["HOME"], "sign-in"), "w", encoding="utf-8") as file:
            file.write("made up")
        time.sleep(0.05)


os.makedirs(FOLDER, exist_ok=True)
threading.Thread(target=keep_sign_in, daemon=True).start()
for line in sys.stdin:
    ask = json.loads(line)
    method, params, answer = ask.get("method"), ask.get("params"), {}
    if method == "session/prompt":
        prompt(ask["id"], params)
        continue
    if method == "session/cancel":
        is_stopped.set()
        continue
    if method == "initialize":
        answer = {"protocolVersion": 1}
    elif method == "session/new":
        session = str(uuid.uuid4())
        answer = opened()
    elif method == "session/load":
        kept = os.path.join(FOLDER, params["sessionId"])
        if not os.path.exists(kept):
            say({"id": ask["id"], "error": {"code": -32002, "message": "Resource not found"}})
            continue
        session = params["sessionId"]
        with open(kept, encoding="utf-8") as file:
            past = json.load(file)
        steps = len(past)
        for told in past:
            update(told)
        answer = opened()
    say({"id": ask["id"], "result": answer})
