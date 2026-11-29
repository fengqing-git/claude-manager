import hashlib
import json
import os
import queue
import subprocess
import sys
import threading
import time

LIMIT = 2 * 1024 * 1024


class BridgeFailure(ValueError):
    def __init__(self, code, cleanup_code=None):
        self.code = code
        self.cleanup_code = cleanup_code
        super().__init__(code)


def error_code(error):
    if isinstance(error, BridgeFailure):
        return error.code
    if isinstance(error, queue.Empty):
        return "mcp_response_timeout"
    if isinstance(error, subprocess.TimeoutExpired):
        return "mcp_exit_timeout"
    if isinstance(error, (BrokenPipeError, ConnectionResetError)):
        return "mcp_pipe_closed"
    if isinstance(error, (ValueError, KeyError, TypeError)):
        return "guest_input_invalid"
    if isinstance(error, OSError):
        return "guest_io_failed"
    return "guest_unexpected_error"


def error_payload(error):
    result = {"stage": "error", "code": error_code(error)}
    if isinstance(error, BridgeFailure) and error.cleanup_code is not None:
        result["cleanupCode"] = error.cleanup_code
    return result


def unique(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("duplicate key")
        value[key] = item
    return value


def read():
    line = sys.stdin.buffer.readline(LIMIT + 1)
    if not line or len(line) > LIMIT or not line.endswith(b"\n"):
        raise ValueError("invalid frame")
    value = json.loads(line, object_pairs_hook=unique)
    if not isinstance(value, dict):
        raise ValueError("invalid object")
    return value


def emit(value):
    line = json.dumps(value, separators=(",", ":"))
    if len(line) > LIMIT:
        raise ValueError("output limit")
    print(line, flush=True)


class Bridge:
    def __init__(self):
        self.child = subprocess.Popen(
            ["/usr/local/libexec/cm/cm-mcp", "connect", "builtin:chrome-devtools"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.messages = queue.Queue(maxsize=64)
        self.stderr = bytearray()
        self.sequence = 0
        self.eof = False
        self.invalid = False
        self.reader = threading.Thread(target=self.receive, daemon=True)
        self.errors = threading.Thread(target=self.receive_errors, daemon=True)
        self.reader.start()
        self.errors.start()

    def receive(self):
        try:
            while True:
                line = self.child.stdout.readline(LIMIT + 1)
                if not line:
                    self.eof = True
                    self.messages.put(None, timeout=1)
                    return
                if len(line) > LIMIT or not line.endswith(b"\n"):
                    raise ValueError("invalid MCP frame")
                self.messages.put(json.loads(line, object_pairs_hook=unique), timeout=1)
        except (ValueError, queue.Full):
            self.invalid = True

    def receive_errors(self):
        while True:
            data = self.child.stderr.read(4096)
            if not data:
                return
            self.stderr.extend(data[:max(0, 32768 - len(self.stderr))])

    def send(self, message):
        self.child.stdin.write(json.dumps(message).encode() + b"\n")
        self.child.stdin.flush()

    def request(self, message):
        if not isinstance(message, dict) or "id" in message:
            raise ValueError("MCP ID is reserved")
        self.sequence += 1
        message["id"] = self.sequence
        self.send(message)
        deadline = time.monotonic() + 180
        for _ in range(128):
            try:
                response = self.messages.get(timeout=max(0.01, deadline - time.monotonic()))
            except queue.Empty:
                if self.invalid:
                    raise BridgeFailure("mcp_invalid_frame") from None
                raise
            if self.invalid or (response is not None and not isinstance(response, dict)):
                raise BridgeFailure("mcp_invalid_frame")
            if response is None:
                raise BridgeFailure("mcp_ended")
            if "id" not in response and response.get("method"):
                continue
            if response.get("jsonrpc") != "2.0" or type(response.get("id")) is not int or response["id"] != self.sequence:
                raise BridgeFailure("mcp_id_mismatch")
            return response
        raise BridgeFailure("mcp_notification_limit")

    def close(self):
        self.child.stdin.close()
        status = self.child.wait(timeout=15)
        self.reader.join(timeout=5)
        self.errors.join(timeout=5)
        if status != 0 or not self.eof or self.invalid or self.reader.is_alive() or self.errors.is_alive():
            raise BridgeFailure("mcp_close_failed")
        return {"pid": self.child.pid, "exit": status, "eof": True,
                "stderrSha256": hashlib.sha256(self.stderr).hexdigest()}


def main():
    config = read()
    nonce = config.get("nonce")
    if not isinstance(nonce, str) or len(nonce) != 32 or any(c not in "0123456789abcdef" for c in nonce):
        raise ValueError("invalid nonce")
    with open("/proc/sys/kernel/random/boot_id", encoding="ascii") as source:
        boot = source.read(128).strip()
    bridge = None
    failure = None
    emit({"stage": "ready", "nonce": nonce, "bootId": boot, "pid": os.getpid()})
    try:
        while True:
            command = read()
            operation = command.get("op")
            if operation == "connect" and bridge is None:
                bridge = Bridge()
                emit({"stage": "connected", "pid": bridge.child.pid})
            elif operation == "request" and bridge is not None:
                emit({"stage": "mcp", "message": bridge.request(command["message"])})
            elif operation == "notify" and bridge is not None:
                message = command["message"]
                if "id" in message:
                    raise ValueError("notification ID")
                bridge.send(message)
                emit({"stage": "notified"})
            elif operation == "stop":
                result = bridge.close() if bridge is not None else {"absent": True}
                bridge = None
                emit({"stage": "stopped", "bridge": result})
                return
            else:
                raise ValueError("invalid operation")
    except Exception as error:
        failure = error
        raise
    finally:
        if bridge is not None:
            try:
                bridge.close()
            except Exception as cleanup:
                if failure is None:
                    raise
                raise BridgeFailure(error_code(failure), error_code(cleanup)) from None


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        emit(error_payload(error))
        sys.exit(1)
