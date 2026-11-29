"""Receive authenticated loopback TURN canaries without allocating or relaying traffic."""

from __future__ import annotations

import copy
import errno
import hashlib
import socket
import struct
import threading
import time

from turn_frames import Credentials, INTEGRITY, MAX_FRAME, observation, parse


class TurnCanary:
    def __init__(self):
        self.credentials = Credentials.fresh()
        self.lock = threading.Lock()
        self.stopping = threading.Event()
        self.sockets, self.threads, self.clients = {}, [], set()
        self.slots = threading.BoundedSemaphore(8)
        self.report = {"kind": "loopback_turn_packet_canary", "external_network_used": False,
                       "relay_allocations": 0, "core_runtime_gate": "not_run", "transports": {},
                       "remaining_clients": None, "threads_stopped": False, "error_types": []}

    def __enter__(self):
        try:
            for family, host, version in ((socket.AF_INET, "127.0.0.1", "4"), (socket.AF_INET6, "::1", "6")):
                for kind, protocol in ((socket.SOCK_DGRAM, "udp"), (socket.SOCK_STREAM, "tcp")):
                    name = protocol + version
                    stream = socket.socket(family, kind)
                    self.sockets[name] = stream
                    if family == socket.AF_INET6:
                        stream.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
                    stream.bind((host, 0))
                    if kind == socket.SOCK_STREAM:
                        stream.listen(8)
                    stream.settimeout(0.2)
                    self.report["transports"][name] = {
                        "port": stream.getsockname()[1], "packets": 0, "accepted_connections": 0, "authenticated": 0,
                        "challenges": 0, "invalid": 0, "unhandled_method": 0, "observations": []}
                    thread = threading.Thread(target=self._udp if protocol == "udp" else self._tcp_accept,
                                              args=(name, stream), daemon=True)
                    self.threads.append(thread)
                    thread.start()
            return self
        except BaseException:
            self.close()
            raise

    def configuration(self):
        if self.stopping.is_set() or len(self.sockets) != 4:
            raise RuntimeError("All four private transport listeners must be active")
        urls = []
        for name in sorted(self.sockets):
            host = "127.0.0.1" if name.endswith("4") else "[::1]"
            urls.append("turn:" + host + ":" + str(self.report["transports"][name]["port"]) +
                        "?transport=" + name[:3])
        return {"urls": urls, "username": self.credentials.username.decode(),
                "credential": self.credentials.password.decode()}

    def _packet(self, name, data, *, possibly_truncated=False):
        try:
            kind = parse(data)[0]
            if kind != 3:
                row, status, response = observation(data, False), "unhandled_method", None
            else:
                response, authenticated = self.credentials.reply(data)
                row = observation(data, authenticated)
                status = "authenticated" if authenticated else "challenges"
        except ValueError:
            row = {"captured_bytes": len(data), "sha256_of_capture": hashlib.sha256(data).hexdigest(),
                   "possibly_truncated": possibly_truncated, "invalid": True}
            try:
                parsed = observation(data, False)
                row.update({"message_type": parsed["message_type"], "attributes": parsed["attributes"]})
            except ValueError:
                pass
            status, response = "invalid", None
        with self.lock:
            record = self.report["transports"][name]
            record["packets"] += 1
            record[status] += 1
            if len(record["observations"]) < 16:
                record["observations"].append(row)
        return response

    def _error(self, error):
        if not self.stopping.is_set():
            with self.lock:
                self.report["error_types"].append(type(error).__name__)

    def _udp(self, name, stream):
        try:
            while not self.stopping.is_set():
                try:
                    data, peer = stream.recvfrom(MAX_FRAME + 1)
                except socket.timeout:
                    continue
                except OSError as error:
                    if getattr(error, "winerror", None) != 10040 and error.errno != errno.EMSGSIZE:
                        raise
                    with self.lock:
                        row = self.report["transports"][name]
                        row["packets"] += 1
                        row["invalid"] += 1
                        if len(row["observations"]) < 16:
                            row["observations"].append({"invalid": True, "capture_unavailable": True,
                                "possibly_truncated": True, "native_error": getattr(error, "winerror", None) or error.errno})
                    continue
                if self.stopping.is_set():
                    return
                response = self._packet(name, data, possibly_truncated=len(data) > MAX_FRAME)
                if response is not None:
                    stream.sendto(response, peer)
        except OSError as error:
            self._error(error)

    def _tcp_accept(self, name, listener):
        try:
            while not self.stopping.is_set():
                try:
                    stream, _ = listener.accept()
                except socket.timeout:
                    continue
                if self.stopping.is_set():
                    stream.close()
                    return
                with self.lock:
                    self.report["transports"][name]["accepted_connections"] += 1
                if not self.slots.acquire(blocking=False):
                    stream.close()
                    continue
                with self.lock:
                    if self.stopping.is_set() or len(self.threads) >= 128:
                        stream.close()
                        self.slots.release()
                        continue
                    self.clients.add(stream)
                    thread = threading.Thread(target=self._tcp, args=(name, stream), daemon=True)
                    self.threads.append(thread)
                    thread.start()
        except OSError as error:
            self._error(error)

    def _read(self, stream, count):
        data = bytearray()
        while len(data) < count:
            block = stream.recv(count - len(data))
            if not block:
                if data:
                    raise EOFError("Partial private TURN frame")
                return None
            data.extend(block)
        return bytes(data)

    def _tcp(self, name, stream):
        try:
            stream.settimeout(5)
            for _ in range(16):
                header = self._read(stream, 20)
                if header is None or self.stopping.is_set():
                    return
                size = struct.unpack("!H", header[2:4])[0]
                if size + 20 > MAX_FRAME or size % 4:
                    self._packet(name, header, possibly_truncated=True)
                    return
                body = self._read(stream, size) if size else b""
                if body is None:
                    raise EOFError("Missing private TURN body")
                response = self._packet(name, header + body)
                if response is None:
                    return
                stream.sendall(response)
                if any(kind == INTEGRITY for kind, _, _ in parse(response)[2]):
                    return
        except (OSError, EOFError) as error:
            self._error(error)
        finally:
            with self.lock:
                self.clients.discard(stream)
            stream.close()
            self.slots.release()

    def snapshot(self):
        with self.lock:
            return copy.deepcopy(self.report)

    def close(self):
        self.stopping.set()
        with self.lock:
            clients = list(self.clients)
        for stream in [*self.sockets.values(), *clients]:
            try:
                stream.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            stream.close()
        deadline = time.monotonic() + 10
        for thread in self.threads:
            thread.join(timeout=max(0, deadline - time.monotonic()))
        with self.lock:
            self.report["remaining_clients"] = len(self.clients)
            self.report["threads_stopped"] = not any(thread.is_alive() for thread in self.threads)
        if self.clients or not self.report["threads_stopped"]:
            raise RuntimeError("The private canary listeners did not stop")

    def __exit__(self, *_):
        self.close()
