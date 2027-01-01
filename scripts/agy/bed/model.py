"""A stand-in for the Gemini API on 127.0.0.1. It keeps every request, and does what the script in the
person's words says: `script([run("echo hi")], [say("done")])` is one list for each time it is asked."""
import http.server
import json
import re
import threading
import time

SCRIPT = re.compile(r"BED:(\[.*\]):DEB", re.S)
TITLE = "title generator"


def say(text):
    return {"say": text}


def think(text):
    return {"think": text}


def pause(seconds):
    return {"pause": seconds}


def call(name, **args):
    return {"call": [name, args]}


def run(command, wait=5000, **args):
    """A shell command, which agy leaves in the background after `wait` milliseconds."""
    return call("run_command", CommandLine=command, toolSummary="bed", WaitMsBeforeAsync=wait, **args)


def fail(code, message, status, *details):
    more = {"details": list(details)} if details else {}
    return {"fail": [code, {"error": {"code": code, "message": message, "status": status, **more}}]}


def script(*turns, before=""):
    return f"{before}BED:{json.dumps(list(turns))}:DEB"


def texts(content):
    return "".join(part.get("text", "") for part in content.get("parts", []))


def answers(content):
    return [part["functionResponse"] for part in content.get("parts", []) if "functionResponse" in part]


def is_for_a_title(body):
    return TITLE in texts(body.get("systemInstruction") or {})


def follow(body):
    """What the last script says for this request."""
    if is_for_a_title(body):
        return [say("Bed title")]
    contents = body.get("contents", [])
    at, turns = None, None
    for index, content in enumerate(contents):
        found = SCRIPT.search(texts(content)) if content.get("role") == "user" else None
        if found:
            at, turns = index, json.loads(found[1])
    if turns is None:
        return [say(f"No script. You said: {texts(contents[-1])[-300:]}" if contents else "Nothing was said.")]
    done = sum(1 for content in contents[at + 1:] if answers(content))
    return turns[done] if done < len(turns) else [say(f"(end of script, turn {done})")]


def _parts(step):
    if "say" in step:
        return [{"text": step["say"]}]
    if "think" in step:
        return [{"text": step["think"], "thought": True}]
    name, args = step["call"]
    return [{"functionCall": {"name": name, "args": args, "id": f"c{time.time_ns()}"}, "thoughtSignature": "c2ln"}]


def _chunk(parts, finish=None):
    candidate = {"content": {"role": "model", "parts": parts}, "index": 0}
    usage = {"promptTokenCount": 100, "candidatesTokenCount": 10, "totalTokenCount": 110}
    return {"candidates": [candidate | ({"finishReason": finish} if finish else {})],
            "usageMetadata": usage, "modelVersion": "bed", "responseId": f"r{time.time_ns()}"}


class Model:
    """`acts(body)` gives the steps for a request; `asked` has each as `{path, headers, body}`."""

    def __init__(self, acts=follow, port=0):
        self.acts, self.asked = acts, []
        model = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def do_GET(self):
                self.told(404, {"error": {"code": 404, "message": "bed: no such page", "status": "NOT_FOUND"}})

            def do_POST(self):
                body = json.loads(self.read() or b"{}")
                model.asked.append({"path": self.path, "headers": dict(self.headers), "body": body})
                steps = model.acts(body)
                if steps and "fail" in steps[0]:
                    return self.told(*steps[0]["fail"])
                if "stream" not in self.path:
                    parts = [part for step in steps if "pause" not in step for part in _parts(step)]
                    return self.told(200, _chunk(parts, "STOP"))
                try:
                    self.stream(steps)
                except OSError:
                    # Whoever asked wants no more of it.
                    self.close_connection = True

            def told(self, code, answer):
                data = json.dumps(answer).encode()
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def stream(self, steps):
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Transfer-Encoding", "chunked")
                self.end_headers()
                for step in steps:
                    if "pause" in step:
                        time.sleep(step["pause"])
                    else:
                        self.put(_chunk(_parts(step)))
                self.put(_chunk([{"text": ""}], "STOP"))
                self.wfile.write(b"0\r\n\r\n")
                self.wfile.flush()

            def put(self, message):
                data = f"data: {json.dumps(message, ensure_ascii=False)}\r\n\r\n".encode()
                self.wfile.write(f"{len(data):x}\r\n".encode() + data + b"\r\n")
                self.wfile.flush()

            def read(self):
                if self.headers.get("Content-Length"):
                    return self.rfile.read(int(self.headers["Content-Length"]))
                data = b""
                while size := int(self.rfile.readline().strip() or b"0", 16):
                    data += self.rfile.read(size)
                    self.rfile.readline()
                self.rfile.readline()
                return data

        server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{server.server_port}"

    def talks(self):
        """The requests of conversations: not those for a title."""
        return [one["body"] for one in list(self.asked) if not is_for_a_title(one["body"])]

    def got(self, since=0):
        """What came back from tools, request by request: each with its answers."""
        return [answers(body["contents"][-1]) for body in self.talks()[since:] if answers(body["contents"][-1])]

    def outputs(self, since=0):
        """The same as plain words, one for each tool."""
        return [json.dumps(one["response"], ensure_ascii=False) for got in self.got(since) for one in got]
