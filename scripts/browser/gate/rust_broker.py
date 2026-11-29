"""Private stdin/stdout handoff to the real standalone Rust SOCKS harness."""

from __future__ import annotations

import json
import os
from pathlib import Path
import signal
import socket
import subprocess


class RustBroker:
    def __init__(self, binary: Path, run: Path, account: str, proxy):
        self.binary = binary
        self.run = run
        self.configuration = {
            "schema_version": 1, "account_id": account,
            "proxy": {"address": "127.0.0.1:" + str(proxy.port),
                      "username": proxy.username.decode(), "password": proxy.password.decode()},
            "dns_resolvers": ["8.8.8.8"],
        }
        self.process = None
        self.client = None
        self.log = None
        self.interrupted_for_test = False
        self.report = {"production_netstack_lifecycle": False, "exit_code": None,
                       "forced_cleanup": False, "interrupted_for_test": False}

    def __enter__(self):
        path = self.run / "private-broker.json"
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_CLOEXEC | os.O_NOFOLLOW, 0o600)
        with os.fdopen(descriptor, "w") as stream:
            json.dump(self.configuration, stream, separators=(",", ":"))
        self.configuration = None
        self.client, server = socket.socketpair()
        try:
            self.log = (self.run / "broker-stderr.log").open("xb")
            self.process = subprocess.Popen(
                [str(self.binary), "--config", str(path)], stdin=server, stdout=server,
                stderr=self.log, close_fds=True, start_new_session=True,
            )
        except BaseException:
            self.client.close()
            if self.log:
                self.log.close()
            raise
        finally:
            server.close()
        return self

    def interrupt_for_test(self):
        if self.process is None or self.process.poll() is not None:
            raise RuntimeError("The owned broker was not running")
        self.interrupted_for_test = True
        self.process.terminate()
        self.process.wait(timeout=5)

    def __exit__(self, *_):
        self.client.close()
        try:
            try:
                self.process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                self.report["forced_cleanup"] = True
                os.killpg(self.process.pid, signal.SIGTERM)
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(self.process.pid, signal.SIGKILL)
                    self.process.wait(timeout=5)
        finally:
            self.log.close()
            self.report.update({"exit_code": self.process.returncode,
                                "interrupted_for_test": self.interrupted_for_test})
