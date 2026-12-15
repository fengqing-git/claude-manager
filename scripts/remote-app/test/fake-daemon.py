#!/usr/bin/env python3
"""A stand-in background service on a Unix socket, to see what an app asks of it.

Usage: fake-daemon.py <socket> <mode> <log>

  silent    accepts connections and never answers the greeting
  dev       greets as a development background service
  outdated  greets as a production one that an update left behind, running accounts

Every control frame a client sends is written to <log> as one line of JSON, so a test can
look for requests such as system.shutdown. Requests themselves are never answered.
"""

import json
import os
import socket
import struct
import sys
import threading

CONTROL = 1


def control_frames(connection):
    buffer = b""
    while True:
        chunk = connection.recv(65536)
        if not chunk:
            return
        buffer += chunk
        while len(buffer) >= 4:
            (length,) = struct.unpack(">I", buffer[:4])
            if len(buffer) < 4 + length:
                break
            body, buffer = buffer[4 : 4 + length], buffer[4 + length :]
            if body and body[0] == CONTROL:
                yield body[1:]


def send(connection, message):
    payload = bytes([CONTROL]) + json.dumps(message).encode()
    connection.sendall(struct.pack(">I", len(payload)) + payload)


def welcome(mode):
    return {
        "welcome": {
            "protocol": 4,
            "daemonVersion": "0.1.59",
            "pid": 4242,
            "profile": "dev" if mode == "dev" else "prod",
            "language": "zh-CN",
            "outdated": mode == "outdated",
            "busy": True,
        }
    }


def serve(connection, mode, log, lock):
    try:
        for index, payload in enumerate(control_frames(connection)):
            with lock:
                log.write(payload.decode("utf-8", "replace") + "\n")
                log.flush()
            if index == 0 and mode != "silent":
                send(connection, welcome(mode))
    except OSError:
        pass
    finally:
        connection.close()


def main():
    path, mode, log_path = sys.argv[1:4]
    if mode not in ("silent", "dev", "outdated"):
        sys.exit(f"unknown mode {mode}")
    if os.path.exists(path):
        os.unlink(path)
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    listener.bind(path)
    listener.listen(16)
    lock = threading.Lock()
    with open(log_path, "a", encoding="utf-8") as log:
        while True:
            connection, _ = listener.accept()
            threading.Thread(
                target=serve, args=(connection, mode, log, lock), daemon=True
            ).start()


if __name__ == "__main__":
    main()
