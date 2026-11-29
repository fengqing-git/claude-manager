"""NUL-delimited DevTools over inherited Windows pipes, never a TCP debugger."""

from __future__ import annotations

import json
import time

MAX_MESSAGE = 4 * 1024 * 1024


class ProtocolError(RuntimeError):
    pass


class PipeClient:
    def __init__(self, receive, send):
        self.receive = receive
        self.send = send
        self.buffer = bytearray()
        self.identifier = 0
        self.event_handler = None
        self.events_seen = 0
        self.closed = False

    def _message(self, deadline):
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Windows DevTools response timed out")
            position = self.buffer.find(0)
            if position >= 0:
                if position == 0 or position > MAX_MESSAGE:
                    raise ProtocolError("Invalid Windows DevTools size")
                frame = bytes(self.buffer[:position])
                del self.buffer[:position + 1]
                try:
                    value = json.loads(frame)
                except (UnicodeError, ValueError) as error:
                    raise ProtocolError("Invalid Windows DevTools JSON") from error
                if not isinstance(value, dict):
                    raise ProtocolError("Windows DevTools object required")
                return value
            if len(self.buffer) > MAX_MESSAGE:
                raise ProtocolError("Windows DevTools frame exceeded its bound")
            self.buffer.extend(self.receive.read_some(min(65536, MAX_MESSAGE + 1 - len(self.buffer)), remaining))

    def call(self, method, params=None, session=None, timeout=20):
        if self.closed or not 0 < timeout <= 90:
            raise ProtocolError("Invalid Windows DevTools state")
        self.identifier += 1
        request = {"id": self.identifier, "method": method, "params": params or {}}
        if session is not None:
            request["sessionId"] = session
        encoded = json.dumps(request, separators=(",", ":")).encode() + b"\0"
        if len(encoded) > MAX_MESSAGE:
            raise ProtocolError("Windows DevTools request exceeded its bound")
        deadline = time.monotonic() + timeout
        offset = 0
        while offset < len(encoded):
            piece = encoded[offset:offset + 65536]
            self.send.write_all(piece, deadline - time.monotonic())
            offset += len(piece)
        while True:
            message = self._message(deadline)
            if "id" not in message:
                self.events_seen += 1
                if self.event_handler is not None:
                    self.event_handler(message)
                continue
            if message["id"] != self.identifier or message.get("sessionId") != session:
                raise ProtocolError("Unexpected Windows DevTools response identity")
            if "error" in message:
                raise ProtocolError("Windows DevTools command failed: " + method)
            result = message.get("result")
            if not isinstance(result, dict):
                raise ProtocolError("Invalid Windows DevTools result")
            return result

    def evaluate(self, expression, session, timeout=20):
        result = self.call("Runtime.evaluate", {"expression": expression, "awaitPromise": True,
                                                "returnByValue": True}, session, timeout)
        if "exceptionDetails" in result or "value" not in result.get("result", {}):
            raise ProtocolError("Windows page probe failed")
        return result["result"]["value"]

    def close(self):
        if self.closed:
            return
        self.closed = True
        self.receive.close()
        self.send.close()
