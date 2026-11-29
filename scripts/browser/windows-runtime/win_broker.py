"""Test-only private IPC broker; never the production account NetStack."""

from __future__ import annotations

import asyncio
import base64
import ipaddress
import json
import secrets
import socket
import struct
import threading

from win_wire import counter, validate


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate diagnostic field")
        result[key] = value
    return result


class DiagnosticBroker:
    def __init__(self, endpoint, port=None, tls=False):
        if tls == (port is not None) or (port is not None and (type(port) is not int or not 0 < port <= 65535)):
            raise ValueError("Choose exactly one bounded diagnostic network mode")
        self.endpoint, self.port, self.tls = endpoint, port, tls
        self.loop = None
        self.task = None
        self.ready = threading.Event()
        self.thread = threading.Thread(target=self._thread, daemon=True)
        self.streams = {}
        self.addresses = set()
        self.enabled = True
        self.generation = 0
        self.stopping = False
        self.report = {"kind": "controlled_public_tls_doh" if tls else "owned_loopback_fixture",
                       "production_cm_netstack_used": False, "requests": 0, "dns_queries": 0,
                       "connects": 0, "rejected": 0, "reads": 0, "writes": 0,
                       "remaining_connections": None, "error_type": None, "stopped": False}

    def __enter__(self):
        self.thread.start()
        if not self.ready.wait(timeout=5):
            self.close()
            raise TimeoutError("Private diagnostic broker did not start")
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

    async def _reply(self, identifier, fields):
        encoded = json.dumps({"v": 1, "id": identifier, **fields}, separators=(",", ":")).encode()
        if not 0 < len(encoded) <= 65536:
            raise ValueError("Invalid diagnostic response size")
        async with self.output:
            await asyncio.to_thread(self.endpoint.write_all, struct.pack(">I", len(encoded)) + encoded, 5)

    async def _resolve(self, host):
        if not isinstance(host, str) or not 0 < len(host) <= 253:
            raise ValueError("Invalid diagnostic DNS name")
        host = host.lower().removesuffix(".")
        if not self.tls:
            return ["127.0.0.1"] if host == "localhost" else None
        from doh_fixture import HOSTS, exchange
        if host not in HOSTS:
            return None
        labels = b"".join(bytes([len(label)]) + label.encode("ascii") for label in host.split(".")) + b"\0"
        query = struct.pack(">6H", secrets.randbits(16), 0x100, 1, 0, 0, 0) + labels + b"\x00\x01\x00\x01"
        _, addresses = await asyncio.to_thread(exchange, query)
        self.addresses.update(addresses)
        self.report["dns_queries"] += 1
        return sorted(addresses)

    async def _execute(self, request):
        identifier, operation = request["id"], request.get("op")
        generation = self.generation
        try:
            if operation == "resolve":
                if set(request) != {"v", "id", "op", "host"}:
                    raise ValueError("Invalid resolve members")
                addresses = await self._resolve(request["host"]) if self.enabled else None
                if not self.enabled or generation != self.generation:
                    addresses = None
                if not addresses:
                    self.report["rejected"] += 1
                    await self._reply(identifier, {"ok": False, "error": "rejected"})
                else:
                    await self._reply(identifier, {"ok": True, "addresses": addresses})
                return
            connection = request.get("connection")
            if not counter(connection):
                raise ValueError("Invalid diagnostic connection")
            if operation == "connect":
                if set(request) != {"v", "id", "op", "connection", "ip", "port"}:
                    raise ValueError("Invalid connect members")
                ip, port = request["ip"], request["port"]
                if not isinstance(ip, str) or type(port) is not int or not 0 < port <= 65535:
                    raise ValueError("Invalid diagnostic destination")
                canonical = str(ipaddress.IPv4Address(ip))
                allowed = (canonical == ip and self.enabled and
                           ((self.tls and ip in self.addresses and port == 443) or
                            (not self.tls and ip == "127.0.0.1" and port == self.port)))
                if not allowed:
                    self.report["rejected"] += 1
                    await self._reply(identifier, {"ok": False, "error": "rejected"})
                    return
                if len(self.streams) >= 64:
                    await self._reply(identifier, {"ok": False, "error": "unavailable"})
                    return
                self.streams[connection] = None
                try:
                    stream = await asyncio.wait_for(asyncio.open_connection(ip, port, family=socket.AF_INET), 8)
                except BaseException:
                    self.streams.pop(connection, None)
                    raise
                if not self.enabled or generation != self.generation:
                    stream[1].close()
                    self.streams.pop(connection, None)
                    await self._reply(identifier, {"ok": False, "error": "closed"})
                    return
                self.streams[connection] = stream
                self.report["connects"] += 1
                await self._reply(identifier, {"ok": True})
                return
            stream = self.streams.get(connection)
            if stream is None:
                await self._reply(identifier, {"ok": False, "error": "closed"})
                return
            incoming, outgoing = stream
            if operation == "read":
                if set(request) != {"v", "id", "op", "connection", "limit"} or type(request["limit"]) is not int or not 0 < request["limit"] <= 16384:
                    raise ValueError("Invalid diagnostic read")
                data = await asyncio.wait_for(incoming.read(request["limit"]), 30)
                self.report["reads"] += 1
                await self._reply(identifier, {"ok": True, "data": base64.b64encode(data).decode()})
            elif operation == "write":
                if set(request) != {"v", "id", "op", "connection", "data"} or not isinstance(request["data"], str):
                    raise ValueError("Invalid diagnostic write")
                data = base64.b64decode(request["data"], validate=True)
                if not 0 < len(data) <= 16384 or base64.b64encode(data).decode() != request["data"]:
                    raise ValueError("Invalid diagnostic write size")
                outgoing.write(data)
                await asyncio.wait_for(outgoing.drain(), 5)
                self.report["writes"] += 1
                await self._reply(identifier, {"ok": True, "count": len(data)})
            elif operation == "close":
                if set(request) != {"v", "id", "op", "connection"}:
                    raise ValueError("Invalid diagnostic close")
                self.streams.pop(connection)[1].close()
                await self._reply(identifier, {"ok": True})
            else:
                raise ValueError("Unknown diagnostic operation")
        except (OSError, asyncio.TimeoutError):
            if operation in {"read", "write"}:
                stream = self.streams.pop(request["connection"], None)
                if stream:
                    stream[1].close()
            await self._reply(identifier, {"ok": False, "error": "closed"})
        except (ValueError, TypeError):
            await self._reply(identifier, {"ok": False, "error": "invalid"})
            raise

    async def _serve(self):
        self.loop = asyncio.get_running_loop()
        self.task = asyncio.current_task()
        self.output = asyncio.Lock()
        tasks = set()
        last_id = last_connection = 0
        self.ready.set()

        def completed(task):
            tasks.discard(task)
            if not task.cancelled() and task.exception() is not None:
                error = task.exception()
                if not self.stopping and not isinstance(error, OSError):
                    self.report["error_type"] = type(error).__name__
                self.task.cancel()
                self.endpoint.close()

        try:
            while True:
                try:
                    prefix = await asyncio.to_thread(self.endpoint.read_exact, 4, None)
                except OSError:
                    break
                length = struct.unpack(">I", prefix)[0]
                if not 0 < length <= 65536:
                    raise ValueError("Invalid diagnostic frame size")
                raw = await asyncio.to_thread(self.endpoint.read_exact, length, 10)
                request = json.loads(raw, object_pairs_hook=unique_object)
                validate(request)
                if request["id"] <= last_id:
                    raise ValueError("Invalid diagnostic message identity")
                last_id = request["id"]
                if request.get("op") == "connect":
                    connection = request.get("connection")
                    if not counter(connection) or connection <= last_connection:
                        raise ValueError("Diagnostic connection IDs cannot be reused")
                    last_connection = connection
                self.report["requests"] += 1
                if len(tasks) >= 256:
                    await self._reply(last_id, {"ok": False, "error": "unavailable"})
                    continue
                task = asyncio.create_task(self._execute(request))
                tasks.add(task)
                task.add_done_callback(completed)
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
            for stream in self.streams.values():
                if stream:
                    stream[1].close()
            self.streams.clear()
            self.report["remaining_connections"] = 0

    def set_enabled(self, enabled):
        completed = threading.Event()

        def change():
            self.enabled = bool(enabled)
            self.generation += 1
            if not enabled:
                for stream in self.streams.values():
                    if stream:
                        stream[1].close()
                self.streams.clear()
            completed.set()
        self.loop.call_soon_threadsafe(change)
        if not completed.wait(timeout=5):
            raise TimeoutError("Diagnostic broker transition did not complete")

    def close(self):
        self.stopping = True
        self.endpoint.close()
        if self.thread.ident:
            self.thread.join(timeout=15)
        if self.thread.is_alive():
            raise RuntimeError("Private diagnostic broker did not stop")

    def __exit__(self, *_):
        self.close()
