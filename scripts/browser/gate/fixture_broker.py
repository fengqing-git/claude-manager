"""Test-only IPC broker restricted to explicitly owned loopback fixtures."""

from __future__ import annotations

import asyncio
import base64
import json
import socket
import struct
import threading

MAX_FRAME = 65536


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate fixture field")
        result[key] = value
    return result


def counter(value):
    return type(value) is int and 0 < value <= 0xffffffff


class FixtureBroker:
    def __init__(self, port, *, additional_loopback_ports=()):
        if type(port) is not int or not 0 < port <= 65535:
            raise ValueError("Invalid owned fixture port")
        self.port = port
        if (not isinstance(additional_loopback_ports, tuple) or len(additional_loopback_ports) > 4 or
                any(type(value) is not int or not 0 < value <= 65535 for value in additional_loopback_ports) or
                len(set(additional_loopback_ports)) != len(additional_loopback_ports) or port in additional_loopback_ports):
            raise ValueError("Only explicit distinct owned loopback fixture ports may be added")
        self.ports = frozenset((port, *additional_loopback_ports))
        self.client, self.server = socket.socketpair()
        self.thread = threading.Thread(target=self._thread, daemon=True)
        self.ready = threading.Event()
        self.loop = None
        self.task = None
        self.report = {"kind": "loopback_fixture_only", "requests": 0, "connects": 0,
                       "rejected": 0, "reads": 0, "writes": 0, "stopped": False,
                       "error_type": None, "remaining_connections": None,
                       "additional_loopback_connects": {str(value): 0 for value in additional_loopback_ports}}

    def __enter__(self):
        self.thread.start()
        if not self.ready.wait(timeout=5):
            self.close()
            raise TimeoutError("Fixture broker did not start")
        return self

    def _thread(self):
        try:
            asyncio.run(self._serve())
        except asyncio.CancelledError:
            pass
        except Exception as error:
            self.report["error_type"] = type(error).__name__
        finally:
            self.report["stopped"] = True

    async def _serve(self):
        self.loop = asyncio.get_running_loop()
        self.task = asyncio.current_task()
        reader, writer = await asyncio.open_connection(sock=self.server)
        streams = {}
        tasks = set()
        output = asyncio.Lock()
        last_id = 0
        last_connection = 0
        self.ready.set()

        async def reply(identifier, fields):
            message = {"v": 1, "id": identifier, **fields}
            data = json.dumps(message, separators=(",", ":")).encode()
            if not 0 < len(data) <= MAX_FRAME:
                raise ValueError("Invalid fixture response size")
            async with output:
                writer.write(struct.pack(">I", len(data)) + data)
                await asyncio.wait_for(writer.drain(), timeout=5)

        async def execute(request):
            operation = request["op"]
            identifier = request["id"]
            try:
                if operation == "resolve":
                    if set(request) != {"v", "id", "op", "host"}:
                        raise ValueError("Invalid fixture resolve")
                    if request["host"] not in {"localhost", "localhost."}:
                        self.report["rejected"] += 1
                        await reply(identifier, {"ok": False, "error": "rejected"})
                    else:
                        await reply(identifier, {"ok": True, "addresses": ["127.0.0.1"]})
                    return
                connection = request.get("connection")
                if not counter(connection):
                    raise ValueError("Invalid fixture connection")
                if operation == "connect":
                    if set(request) != {"v", "id", "op", "connection", "ip", "port"}:
                        raise ValueError("Invalid fixture connect")
                    if request["ip"] != "127.0.0.1" or type(request["port"]) is not int or request["port"] not in self.ports:
                        self.report["rejected"] += 1
                        await reply(identifier, {"ok": False, "error": "rejected"})
                        return
                    if len(streams) >= 64:
                        await reply(identifier, {"ok": False, "error": "unavailable"})
                        return
                    streams[connection] = None
                    stream = await asyncio.wait_for(
                        asyncio.open_connection("127.0.0.1", request["port"]), timeout=5)
                    streams[connection] = stream
                    self.report["connects"] += 1
                    if request["port"] != self.port:
                        self.report["additional_loopback_connects"][str(request["port"])] += 1
                    await reply(identifier, {"ok": True})
                    return
                stream = streams.get(connection)
                if stream is None:
                    await reply(identifier, {"ok": False, "error": "closed"})
                    return
                incoming, outgoing = stream
                if operation == "read":
                    limit = request.get("limit")
                    if set(request) != {"v", "id", "op", "connection", "limit"} or type(limit) is not int or not 0 < limit <= 16384:
                        raise ValueError("Invalid fixture read")
                    data = await asyncio.wait_for(incoming.read(limit), timeout=30)
                    self.report["reads"] += 1
                    await reply(identifier, {"ok": True, "data": base64.b64encode(data).decode()})
                elif operation == "write":
                    if set(request) != {"v", "id", "op", "connection", "data"} or not isinstance(request["data"], str):
                        raise ValueError("Invalid fixture write")
                    data = base64.b64decode(request["data"], validate=True)
                    if not 0 < len(data) <= 16384 or base64.b64encode(data).decode() != request["data"]:
                        raise ValueError("Invalid fixture write size")
                    outgoing.write(data)
                    await asyncio.wait_for(outgoing.drain(), timeout=5)
                    self.report["writes"] += 1
                    await reply(identifier, {"ok": True, "count": len(data)})
                elif operation == "close":
                    if set(request) != {"v", "id", "op", "connection"}:
                        raise ValueError("Invalid fixture close")
                    streams.pop(connection)[1].close()
                    await reply(identifier, {"ok": True})
                else:
                    raise ValueError("Invalid fixture operation")
            except (OSError, asyncio.TimeoutError):
                if operation != "resolve":
                    failed_stream = streams.pop(connection, None)
                    if failed_stream is not None:
                        failed_stream[1].close()
                await reply(identifier, {"ok": False, "error": "closed"})
            except (ValueError, TypeError):
                await reply(identifier, {"ok": False, "error": "invalid"})
                writer.close()

        def completed(task):
            tasks.discard(task)
            if not task.cancelled() and task.exception() is not None:
                writer.close()

        try:
            while True:
                try:
                    prefix = await reader.readexactly(4)
                except asyncio.IncompleteReadError:
                    break
                length = struct.unpack(">I", prefix)[0]
                if not 0 < length <= MAX_FRAME:
                    raise ValueError("Invalid fixture frame size")
                request = json.loads(await reader.readexactly(length), object_pairs_hook=unique_object)
                if not isinstance(request, dict) or type(request.get("v")) is not int or request["v"] != 1:
                    raise ValueError("Invalid fixture version")
                identifier = request.get("id")
                if not counter(identifier) or identifier <= last_id:
                    raise ValueError("Invalid fixture request order")
                last_id = identifier
                if request.get("op") == "connect":
                    connection = request.get("connection")
                    if not counter(connection) or connection <= last_connection:
                        raise ValueError("Invalid fixture connection order")
                    last_connection = connection
                self.report["requests"] += 1
                if len(tasks) >= 256:
                    await reply(identifier, {"ok": False, "error": "unavailable"})
                    continue
                task = asyncio.create_task(execute(request))
                tasks.add(task)
                task.add_done_callback(completed)
        finally:
            for task in tasks:
                task.cancel()
            try:
                await asyncio.gather(*tasks, return_exceptions=True)
            finally:
                for stream in streams.values():
                    if stream:
                        stream[1].close()
                streams.clear()
                self.report["remaining_connections"] = 0
                writer.close()
                try:
                    await asyncio.wait_for(writer.wait_closed(), timeout=3)
                except (OSError, asyncio.CancelledError):
                    pass

    def close(self):
        self.client.close()
        try:
            if self.thread.ident:
                self.thread.join(timeout=2)
            if self.thread.is_alive() and self.loop and self.task:
                try:
                    self.loop.call_soon_threadsafe(self.task.cancel)
                except RuntimeError:
                    # The loop may already have closed while its thread unwinds.
                    if not self.loop.is_closed():
                        raise
            if self.thread.ident:
                self.thread.join(timeout=5)
            if self.thread.is_alive():
                raise RuntimeError("Owned fixture broker did not stop")
        finally:
            self.server.close()

    def __exit__(self, *_):
        self.close()
