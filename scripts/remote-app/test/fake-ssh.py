#!/usr/bin/env python3
"""Stands in for ssh in the local tests of remote-app.sh, so nothing leaves this Mac.

It takes the arguments remote-app.sh gives ssh and checks the PowerShell it would run on
Windows. Without -L that is the question which ports are taken, answered with "taken " and
FAKE_TAKEN (ranges and ports). With -L it plays the relay: it listens on the -L socket and
prints what the relay prints. FAKE_RELAY picks how that goes: ok (the default), no_daemon,
port_busy, port_busy_once, protocol_differs, ssh_fail, auth_fail (both at the first call),
relay_ssh_fail (at the relay's call) or drop (the connection dies a second after it is ready);
port_busy_once acts like ok the second time for the same data folder. With FAKE_RELAY_TARGET
naming a Unix socket, each connection is passed on to it; otherwise each is closed at once. It
ends, removing the socket, when its input ends. It logs to stderr, and adds the time, kind
(pick or relay), mode and port of each call to the file FAKE_SSH_CALLS names, if any.
"""

import os
import re
import select
import signal
import socket
import sys
import threading
import time

MODES = (
    "ok",
    "no_daemon",
    "port_busy",
    "port_busy_once",
    "protocol_differs",
    "ssh_fail",
    "auth_fail",
    "relay_ssh_fail",
    "drop",
)
RELAY = re.compile(
    r"& '((?:[^']|'')*)' --listen 127\.0\.0\.1:(\d+); exit \$LASTEXITCODE"
)
PICK = (
    "netsh int ipv4 show excludedportrange protocol=tcp",
    "Get-NetTCPConnection -State Listen",
    "'taken '",
)
EXCLUDED = (23420, 23619)
TAKEN = "10549-13477 50000-50059 135 445 5985"


def log(message):
    sys.stderr.write("fake-ssh: %s\n" % message)
    sys.stderr.flush()


def die(message, status=255):
    log(message)
    sys.exit(status)


def relay_says(line):
    sys.stdout.write(line + "\r\n")
    sys.stdout.flush()


def parse(argv):
    """The options, the -L forward (or None), the host and the remote command."""
    options, forward, index = [], None, 0
    while index < len(argv) and argv[index].startswith("-"):
        flag = argv[index]
        if flag in ("-o", "-i", "-L"):
            if index + 1 >= len(argv):
                die("%s needs a value" % flag)
            if flag == "-L":
                forward = argv[index + 1]
            else:
                options.append("%s %s" % (flag, argv[index + 1]))
            index += 2
        else:
            options.append(flag)
            index += 1
    rest = argv[index:]
    if len(rest) != 2:
        die("expected options, a host and one remote command: %r" % argv)
    command = rest[1]
    # Windows' SSH server hands the command to PowerShell inside double quotes.
    if '"' in command or "\n" in command:
        die("a remote command with a double quote or a line break: %r" % command, 1)
    return options, forward, rest[0], command


def relay_of(command):
    """The program and port of the relay the remote command starts."""
    relay = RELAY.fullmatch(command)
    if not relay:
        die("not the expected relay command: %r" % command, 1)
    return relay.group(1).replace("''", "'"), int(relay.group(2))


def note(kind, mode, port=""):
    calls = os.environ.get("FAKE_SSH_CALLS")
    if calls:
        with open(calls, "a") as file:
            file.write("%.3f %s %s %s\n" % (time.time(), kind, mode, port))


def fail_to_connect(host, mode):
    if mode in ("ssh_fail", "relay_ssh_fail"):
        sys.stderr.write("ssh: connect to host %s port 22: Connection refused\n" % host.split("@")[-1])
    else:
        sys.stderr.write("%s: Permission denied (publickey).\n" % host)
    return 255


def first_time(socket_path, marker):
    """Whether this is the first call to ask for this data folder."""
    path = os.path.join(os.path.dirname(socket_path), marker)
    if os.path.exists(path):
        return False
    open(path, "w").close()
    return True


def remove(path):
    try:
        os.unlink(path)
    except FileNotFoundError:
        pass


def listen(path):
    remove(path)
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        listener.bind(path)
        os.chmod(path, 0o600)
        listener.listen(16)
    except OSError as error:
        die("could not listen on %s: %s" % (path, error))
    log("listening on %s" % path)
    return listener


def pump(source, sink):
    try:
        while True:
            data = source.recv(65536)
            if not data:
                break
            sink.sendall(data)
    except OSError:
        pass
    try:
        sink.shutdown(socket.SHUT_WR)
    except OSError:
        pass


def bridge(connection, target):
    upstream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        upstream.connect(target)
    except OSError as error:
        log("could not reach %s: %s" % (target, error))
        connection.close()
        upstream.close()
        return
    log("connection passed on to %s" % target)
    back = threading.Thread(target=pump, args=(upstream, connection), daemon=True)
    back.start()
    pump(connection, upstream)
    back.join()
    connection.close()
    upstream.close()


def serve(listener, target, drop):
    """Accepts connections until the input ends (0) or, with drop, for a second (255)."""
    deadline = time.monotonic() + 1.0 if drop else None
    while True:
        timeout = None if deadline is None else max(0.0, deadline - time.monotonic())
        ready, _, _ = select.select([0, listener], [], [], timeout)
        if deadline is not None and time.monotonic() >= deadline:
            log("connection lost")
            return 255
        if listener in ready:
            connection, _ = listener.accept()
            if target:
                threading.Thread(target=bridge, args=(connection, target), daemon=True).start()
            else:
                log("connection closed at once")
                connection.close()
        if 0 in ready and not os.read(0, 65536):
            log("input ended")
            return 0


def pick(host, mode, command):
    """Answers the question which ports are taken, as Windows would."""
    note("pick", mode)
    log("host=%s" % host)
    if mode in ("ssh_fail", "auth_fail"):
        return fail_to_connect(host, mode)
    if not all(part in command for part in PICK):
        die("not the expected question about ports: %r" % command, 1)
    relay_says("taken " + os.environ.get("FAKE_TAKEN", TAKEN))
    return 0


def main():
    options, forward, host, command = parse(sys.argv[1:])
    mode = os.environ.get("FAKE_RELAY") or "ok"
    if mode not in MODES:
        die("unknown FAKE_RELAY %r" % mode, 2)
    log("options: %s" % " ".join(options))
    if forward is None:
        return pick(host, mode, command)
    log("host=%s" % host)
    try:
        path, address, forward_port = forward.rsplit(":", 2)
    except ValueError:
        die("not a socket forward: %r" % forward)
    exe, port = relay_of(command)
    note("relay", mode, port)
    log("exe=%s" % exe)
    log("port=%d mode=%s" % (port, mode))
    if address != "127.0.0.1" or forward_port != str(port):
        die("the forward %r does not lead to the relay's port %d" % (forward, port))
    if not 20000 <= port <= 39999 or EXCLUDED[0] <= port <= EXCLUDED[1]:
        die("port %d is outside 20000-39999 or in a range Windows keeps" % port)

    if mode == "relay_ssh_fail":
        return fail_to_connect(host, mode)
    if mode == "no_daemon":
        relay_says("NO_DAEMON")
        return 4
    if mode == "protocol_differs":
        relay_says("DAEMON 9.9.9")
        return 6
    relay_says("DAEMON 0.0.0-fake")
    if mode == "port_busy" or (mode == "port_busy_once" and first_time(path, "fake-busy-done")):
        relay_says("PORT_BUSY")
        return 3
    listener = listen(path)
    try:
        relay_says("LISTENING 127.0.0.1:%d" % port)
        return serve(listener, os.environ.get("FAKE_RELAY_TARGET"), mode == "drop")
    finally:
        listener.close()
        remove(path)
        log("socket removed")


def stop(number, _frame):
    raise SystemExit(128 + number)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
    sys.exit(main())
