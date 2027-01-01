"""One scene: the made-up Gemini, the clients, a record of what was said, and what has to be so."""
import json
import os
import subprocess
import threading
import time

from .client import INIT, Agy, allow, until
from .model import Model, follow

HOME = os.environ["HOME"]
WORK = os.getcwd()
CLI = f"{HOME}/.gemini/antigravity-cli"
CONFIG = f"{HOME}/.gemini/config"
SETTINGS = f"{CLI}/settings.json"
OUT = os.environ.get("BED_OUT", "/out")
KEY = "bed-not-a-key"
LONGEST = 6000


def short(value, limit=600):
    text = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
    return text if len(text) <= limit else f"{text[:limit]}…(+{len(text) - limit})"


def trimmed(value):
    """Pictures and other very long values cut, so that a recording stays a small file."""
    if isinstance(value, str):
        return value if len(value) <= LONGEST else f"{value[:200]}…(+{len(value) - 200})"
    if isinstance(value, list):
        return [trimmed(one) for one in value]
    if isinstance(value, dict):
        return {name: trimmed(one) for name, one in value.items()}
    return value


def write(path, content):
    """Writes a file as somebody else than agy, which is noted for `scenes.py`."""
    if path.startswith(f"{HOME}/.gemini/"):
        with open(f"{OUT}/put.txt", "a", encoding="utf-8") as file:
            file.write(path.removeprefix(f"{HOME}/.gemini/") + "\n")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as file:
        file.write(content if isinstance(content, str) else json.dumps(content))


def read(path):
    with open(path, encoding="utf-8") as file:
        return file.read()


def running(words):
    """The command lines that have `words` in them."""
    lines = subprocess.run(["ps", "-eo", "args"], capture_output=True, text=True).stdout.splitlines()
    return [line for line in lines if words in line]


def option_of(answer, name):
    """The values an option of a conversation can have."""
    options = answer.get("configOptions") or []
    return next(([one["value"] for one in option["options"]] for option in options if option["id"] == name), [])


class Scene:
    def __init__(self, name, acts=follow, settings=None):
        self.name = name
        self.began = time.monotonic()
        self.lock = threading.Lock()
        self.sample = open(f"{OUT}/{name}.jsonl", "w", buffering=1, encoding="utf-8")
        self.log = open(f"{OUT}/{name}.stderr.log", "ab")
        self.model = Model(acts)
        self.key = {"GEMINI_API_KEY": KEY, "GOOGLE_GEMINI_BASE_URL": self.model.url}
        self.clients = []
        self.configure(**(settings or {}))

    def configure(self, **settings):
        """agy's own settings; without the first it would want a Google account."""
        write(SETTINGS, {"modelProvider": "gemini", **settings})

    def record(self, client, side, message):
        line = {"ms": round((time.monotonic() - self.began) * 1000), "client": client, "from": side,
                "message": trimmed(message)}
        with self.lock:
            if not self.sample.closed:
                self.sample.write(json.dumps(line, ensure_ascii=False) + "\n")

    def step(self, words):
        print(f"\n## {words}", flush=True)

    def show(self, title, value, limit=600):
        print(f"{title}: {short(value, limit)}", flush=True)

    def check(self, words, fine):
        """A fact the app relies on, in words; one that is not so makes the scene fail."""
        print(f"{'ok  ' if fine else 'WRONG'} {words}", flush=True)

    def same(self, words, now, wanted):
        """`check` of a value, which tells what it is instead."""
        fine = now == wanted
        self.check(words if fine else f"{words}: {short(now)} and not {short(wanted)}", fine)

    def has(self, words, now, *wanted):
        """`check` that a text has all of these in it."""
        text = now if isinstance(now, str) else json.dumps(now, ensure_ascii=False)
        missing = [one for one in wanted if one not in text]
        self.check(f"{words}: no {missing} in {short(text)}" if missing else words, not missing)

    def becomes(self, words, find, wanted, seconds=20):
        """`same`, with some time."""
        until(lambda: find() == wanted, seconds)
        self.same(words, find(), wanted)

    def app(self, name="a", init=INIT, env=None, **options):
        """`agy acp` with a key, once it answered."""
        client = Agy(name, self.record, env={**self.key, **(env or {})}, log=self.log, **options)
        self.clients.append(client)
        if init:
            client.hello = client.ask("initialize", init)
        return client

    def open(self, client, cwd=WORK, mcp=(), **more):
        """A new conversation: its id and all that agy said of it."""
        answer = client.ask("session/new", {"cwd": cwd, "mcpServers": list(mcp), **more})
        if not answer or "result" not in answer:
            raise SystemExit(f"session/new: {short(answer)}")
        return answer["result"]["sessionId"], answer["result"]

    def begin(self, client, conversation, words):
        blocks = words if isinstance(words, list) else [{"type": "text", "text": words}]
        return client.begin("session/prompt", {"sessionId": conversation, "prompt": blocks})

    def say(self, client, conversation, words, seconds=40):
        """A turn. Where in `client.seen` it began, and its end: a reason, an error or None."""
        since = len(client.seen)
        answer = client.end_of(self.begin(client, conversation, words), seconds)
        return since, answer and (answer.get("result") or answer)

    def load(self, client, conversation, cwd=WORK, method="session/load"):
        """Opens it again: where in `client.seen` that began, and the answer."""
        since = len(client.seen)
        return since, client.ask(method, {"sessionId": conversation, "cwd": cwd, "mcpServers": []})

    def tell(self, client, since=0, limit=500):
        """What was said since, for whoever reads this."""
        for message in client.seen[since:]:
            if message.get("method") == "session/update":
                update = message["params"]["update"]
                if update["sessionUpdate"] not in ("available_commands_update", "usage_update"):
                    self.show("  <", update, limit)
            elif "method" in message:
                self.show(f"  << {message['method']}", message.get("params"), limit)

    def command(self, *words, env=None, seconds=30):
        """One run of agy with the key; its status and all it printed."""
        done = subprocess.run(["agy", *words], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                              timeout=seconds, env={**os.environ, **self.key, **(env or {})})
        return done.returncode, done.stdout + done.stderr

    def end(self):
        for client in self.clients:
            client.close()
        with open(f"{OUT}/{self.name}.model.jsonl", "w", encoding="utf-8") as file:
            for one in self.model.asked:
                body = {name: value for name, value in one["body"].items() if name not in ("systemInstruction", "tools")}
                file.write(json.dumps({"path": one["path"], "body": trimmed(body)}, ensure_ascii=False) + "\n")
        self.sample.close()
        self.log.close()


__all__ = ["CLI", "CONFIG", "HOME", "KEY", "OUT", "SETTINGS", "WORK", "Scene", "allow", "option_of", "read", "running",
           "short", "until", "write"]
