"""Bounded DevTools messages over inherited pipes, with no network listener."""

from __future__ import annotations

import json
import os
import select
import time

MAX_MESSAGE = 4 * 1024 * 1024


class ProtocolError(RuntimeError):
    pass


class PipeClient:
    def __init__(self, reader: int, writer: int):
        self.reader = reader
        self.writer = writer
        os.set_blocking(reader, False)
        os.set_blocking(writer, False)
        self.buffer = bytearray()
        self.next_id = 1
        self.closed = False
        self.events_seen = 0
        self.event_handler = None

    def close(self):
        if not self.closed:
            self.closed = True
            os.close(self.reader)
            os.close(self.writer)

    def _receive(self, deadline: float):
        while True:
            if time.monotonic() >= deadline:
                raise TimeoutError("DevTools response timed out")
            position = self.buffer.find(0)
            if position >= 0:
                if position == 0 or position > MAX_MESSAGE:
                    raise ProtocolError("Invalid DevTools frame size")
                frame = bytes(self.buffer[:position])
                del self.buffer[:position + 1]
                try:
                    value = json.loads(frame)
                except (ValueError, UnicodeDecodeError) as error:
                    raise ProtocolError("Invalid DevTools frame") from error
                if not isinstance(value, dict):
                    raise ProtocolError("Invalid DevTools object")
                return value
            if len(self.buffer) > MAX_MESSAGE:
                raise ProtocolError("DevTools frame exceeded its limit")
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([self.reader], [], [], remaining)[0]:
                raise TimeoutError("DevTools response timed out")
            try:
                chunk = os.read(self.reader, min(65536, MAX_MESSAGE + 1 - len(self.buffer)))
            except BlockingIOError:
                continue
            if not chunk:
                raise ProtocolError("DevTools pipe closed")
            self.buffer.extend(chunk)

    def call(self, method: str, params=None, session=None, timeout: float = 20):
        if self.closed or not 0 < timeout <= 90:
            raise ProtocolError("Invalid DevTools request state")
        identifier = self.next_id
        self.next_id += 1
        request = {"id": identifier, "method": method, "params": params or {}}
        if session is not None:
            request["sessionId"] = session
        data = json.dumps(request, separators=(",", ":")).encode() + b"\0"
        if len(data) > MAX_MESSAGE:
            raise ProtocolError("DevTools request exceeded its limit")
        deadline = time.monotonic() + timeout
        written = 0
        while written < len(data):
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([], [self.writer], [], remaining)[1]:
                raise TimeoutError("DevTools write timed out")
            try:
                count = os.write(self.writer, data[written:written + 65536])
            except BlockingIOError:
                continue
            if count <= 0:
                raise ProtocolError("DevTools pipe closed while writing")
            written += count
        while True:
            reply = self._receive(deadline)
            if "id" not in reply:
                self.events_seen += 1
                if self.event_handler is not None:
                    self.event_handler(reply)
                continue
            if reply["id"] != identifier or reply.get("sessionId") != session:
                raise ProtocolError("Unexpected DevTools response identity")
            if "error" in reply:
                # Upstream error text can contain page content or query strings.
                raise ProtocolError("DevTools command failed: " + method)
            result = reply.get("result")
            if not isinstance(result, dict):
                raise ProtocolError("Invalid DevTools result")
            return result

    def evaluate(self, expression: str, session: str, timeout: float = 20):
        result = self.call("Runtime.evaluate", {
            "expression": expression, "awaitPromise": True, "returnByValue": True,
        }, session=session, timeout=timeout)
        if "exceptionDetails" in result or "value" not in result.get("result", {}):
            raise ProtocolError("Page probe failed")
        return result["result"]["value"]
