import hashlib
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time

SERVER_SOURCE = __CM_FIXTURE_SERVER__
namespace = {}
exec(compile(SERVER_SOURCE, "owned-local-server.py", "exec"), namespace)
FixtureServer = namespace["FixtureServer"]
hmr_namespace = {"PINS": json.loads(__CM_FIXTURE_PINS__)}
exec(compile(__CM_FIXTURE_HMR_HELPER__, "owned-hmr-controller.py", "exec"), hmr_namespace)
HMR_SERVER_SOURCE = __CM_FIXTURE_HMR_SERVER__
MAX_LINE = 2 * 1024 * 1024


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def read_json():
    line = sys.stdin.buffer.readline(MAX_LINE + 1)
    if not line or len(line) > MAX_LINE or not line.endswith(b"\n"):
        raise ValueError("missing or oversized controller input")
    value = json.loads(line, object_pairs_hook=unique_object)
    if not isinstance(value, dict):
        raise ValueError("controller input must be an object")
    return value


def emit(value):
    data = json.dumps(value, separators=(",", ":"))
    if len(data) > MAX_LINE:
        raise ValueError("controller output exceeded its bound")
    print(data, flush=True)


class Bridge:
    def __init__(self):
        self.process = subprocess.Popen(
            ["/usr/local/libexec/cm/cm-mcp", "connect", "builtin:chrome-devtools"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.messages = queue.Queue(maxsize=64)
        self.stderr = bytearray()
        self.eof = False
        self.invalid = False
        self.thread = threading.Thread(target=self.read, daemon=True)
        self.errors = threading.Thread(target=self.read_errors, daemon=True)
        self.thread.start()
        self.errors.start()
        self.sequence = 0

    def read(self):
        try:
            while True:
                line = self.process.stdout.readline(MAX_LINE + 1)
                if not line:
                    self.eof = True
                    self.messages.put(None, timeout=1)
                    return
                if len(line) > MAX_LINE or not line.endswith(b"\n"):
                    raise ValueError("invalid MCP frame")
                self.messages.put(json.loads(line, object_pairs_hook=unique_object), timeout=1)
        except (ValueError, queue.Full):
            self.invalid = True
            try:
                self.messages.put({"invalid": True}, timeout=1)
            except queue.Full:
                pass

    def read_errors(self):
        while True:
            block = self.process.stderr.read(4096)
            if not block:
                return
            self.stderr.extend(block[:max(0, 32768 - len(self.stderr))])

    def request(self, message):
        if not isinstance(message, dict) or "id" in message:
            raise ValueError("fixture assigns MCP request IDs")
        self.sequence += 1
        if self.sequence > 9007199254740991:
            raise ValueError("MCP request ID exhausted")
        message["id"] = self.sequence
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        self.process.stdin.flush()
        deadline = time.monotonic() + 180
        for _ in range(128):
            response = self.messages.get(timeout=max(0.01, deadline - time.monotonic()))
            if response is None or not isinstance(response, dict) or response.get("invalid"):
                raise ValueError("MCP EOF or malformed response")
            if "id" not in response and response.get("method"):
                continue
            if response.get("jsonrpc") != "2.0" or type(response.get("id")) is not int or response["id"] != self.sequence:
                raise ValueError("unexpected MCP response ID")
            return response
        raise ValueError("excessive MCP notifications")

    def notify(self, message):
        if not isinstance(message, dict) or "id" in message:
            raise ValueError("invalid notification")
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        self.process.stdin.flush()

    def close(self):
        self.process.stdin.close()
        status = self.process.wait(timeout=15)
        self.thread.join(timeout=5)
        self.errors.join(timeout=5)
        if status != 0 or self.thread.is_alive() or self.errors.is_alive() or not self.eof or self.invalid:
            raise ValueError("MCP bridge did not finish normally")
        return {"pid": self.process.pid, "exit": status, "stdout_eof": True,
                "stderr_sha256": hashlib.sha256(self.stderr).hexdigest()}


def main():
    config = read_json()
    nonce, port = config["nonce"], config["port"]
    if (not isinstance(nonce, str) or len(nonce) != 34 or
            any(character not in "0123456789abcdef" for character in nonce[:32]) or nonce[32:] not in ("-a", "-b") or
            type(port) is not int or not 0 < port < 65536):
        raise ValueError("invalid fixed server contract")
    server = FixtureServer(port, nonce)
    bridge = None
    hmr = None
    work = tempfile.mkdtemp(prefix="cm-local-" + nonce + "-")
    os.chmod(work, 0o700)
    with open("/proc/sys/kernel/random/boot_id", encoding="ascii") as source:
        boot = source.read(128).strip()
    emit({"stage": "ready", "nonce": nonce, "boot_id": boot,
          "pid": os.getpid(), "server": server.snapshot(), "work": work})
    try:
        while True:
            value = read_json()
            operation = value["op"]
            if operation == "connect":
                if bridge is not None:
                    raise ValueError("bridge already exists")
                bridge = Bridge()
                emit({"stage": "connected", "pid": bridge.process.pid, "binary": "/usr/local/libexec/cm/cm-mcp"})
            elif operation == "request":
                emit({"stage": "mcp", "message": bridge.request(value["message"])})
            elif operation == "notify":
                bridge.notify(value["message"])
                emit({"stage": "notified"})
            elif operation == "disconnect":
                receipt = bridge.close()
                bridge = None
                emit({"stage": "disconnected", "receipt": receipt})
            elif operation == "stats":
                emit({"stage": "stats", "server": server.snapshot()})
            elif operation == "offline":
                if type(value["enabled"]) is not bool:
                    raise ValueError("invalid offline switch")
                server.offline = value["enabled"]
                emit({"stage": "offline", "enabled": server.offline})
            elif operation == "hmr-install":
                if hmr is not None:
                    raise ValueError("HMR fixture already exists")
                directory = hmr_namespace["receive"](work, value["size"], value["sha256"])
                hmr = hmr_namespace["Hmr"](directory, nonce, value["port"], HMR_SERVER_SOURCE)
                emit({"stage": "hmr-ready", "child": hmr.ready, "archive_sha256": value["sha256"]})
            elif operation == "hmr-update":
                emit({"stage": "hmr-updated", "child": hmr.update()})
            elif operation == "hmr-stop":
                receipt = hmr.close()
                hmr = None
                emit({"stage": "hmr-stopped", "child": receipt})
            elif operation == "stop":
                if hmr is not None:
                    hmr.close()
                    hmr = None
                receipt = bridge.close() if bridge is not None else {"already_disconnected": True}
                bridge = None
                snapshot = server.snapshot()
                if snapshot["fatal"] is not None:
                    raise ValueError("unexpected fixture server failure")
                emit({"stage": "stopped", "bridge": receipt, "server": snapshot})
                return
            else:
                raise ValueError("unknown fixture operation")
    finally:
        try:
            if hmr is not None:
                hmr.close()
        finally:
            try:
                if bridge is not None:
                    bridge.close()
            finally:
                server.close()


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        emit({"stage": "error", "kind": type(error).__name__})
        sys.exit(1)
