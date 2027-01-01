"""A small client for `agy acp`: JSON-RPC with one message a line, every one of them kept."""
import json
import os
import subprocess
import threading
import time

INIT = {
    "protocolVersion": 1,
    "clientInfo": {"name": "bed", "title": "Test bed", "version": "0"},
    "clientCapabilities": {
        "fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False, "auth": {"terminal": True},
        "elicitation": {"form": {}, "url": {}},
    },
}
NOT_HERE = {"error": {"code": -32601, "message": "not here"}}


def until(find, seconds=20, every=0.02):
    """What `find` gives as soon as that is something."""
    end = time.monotonic() + seconds
    while not (found := find()) and time.monotonic() < end:
        time.sleep(every)
    return found


def choose(kind):
    """Answers each question with the first option of that kind."""
    def answer(message):
        if message["method"] != "session/request_permission":
            return NOT_HERE
        for option in message["params"]["options"]:
            if option["kind"].startswith(kind):
                return {"result": {"outcome": {"outcome": "selected", "optionId": option["optionId"]}}}
        return {"result": {"outcome": {"outcome": "cancelled"}}}
    return answer


allow = choose("allow_once")
refuse = choose("reject")


class Agy:
    """One `agy acp`. `answer(message)` says what a question of agy's gets; None leaves it open."""

    def __init__(self, name, record, args=(), env=None, answer=allow, log=None, program=("agy", "acp")):
        self.name, self.record, self.answer = name, record, answer
        self.program = subprocess.Popen(
            [*program, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True, bufsize=1,
            encoding="utf-8", env={**os.environ, **(env or {})})
        self.seen, self.answers, self.number, self.lock = [], {}, 0, threading.Lock()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.program.stdout:
            message = json.loads(line)
            self.record(self.name, "server", message)
            self.seen.append(message)
            if "method" in message and "id" in message:
                if (answer := self.answer(message)) is not None:
                    self.send({"id": message["id"], **answer})
            elif "id" in message:
                self.answers[message["id"]] = message

    def send(self, message):
        message = {"jsonrpc": "2.0", **message}
        with self.lock:
            self.record(self.name, "client", message)
            self.program.stdin.write(json.dumps(message) + "\n")
            self.program.stdin.flush()

    def begin(self, method, params):
        """A request; its number, for `end_of`."""
        self.number += 1
        self.send({"id": self.number, "method": method, "params": params})
        return self.number

    def end_of(self, number, seconds=30):
        """Its answer; None without one until then."""
        return until(lambda: self.answers.get(number), seconds)

    def ask(self, method, params, seconds=30):
        return self.end_of(self.begin(method, params), seconds)

    def tell(self, method, params):
        self.send({"method": method, "params": params})

    def updates(self, kind=None, since=0):
        """What it told of conversations from `seen[since]` on."""
        found = [one["params"]["update"] for one in self.seen[since:] if one.get("method") == "session/update"]
        return [update for update in found if kind in (None, update["sessionUpdate"])]

    def said(self, since=0, kind="agent_message_chunk"):
        return "".join(update["content"].get("text", "") for update in self.updates(kind, since))

    def questions(self, since=0, method="session/request_permission"):
        return [one["params"] for one in self.seen[since:] if one.get("method") == method and "id" in one]

    def close(self, seconds=5):
        """Ends it the way the app does; how it ended."""
        try:
            self.program.stdin.close()
            return self.program.wait(seconds)
        except (OSError, subprocess.TimeoutExpired):
            self.program.kill()
            return self.program.wait()
