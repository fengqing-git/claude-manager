"""The relay between the app and a conversation's `agy acp`: the end of it that the app holds.

Run by the daemon as `python3 -I -c <loader>`, which takes this program off its input; the files it
is made of are listed in `chat/agy/program.rs`, this one last. It starts the conversation's keeper
(keeper.py), or finds the one there is after a break, then only passes on what either says. When the
app is gone this ends, and the keeper stays for a while. Of what is said nothing is ever written
down but to the app, and of an error only its kind.
"""

import contextlib
import fcntl
import json
import os
import re
import secrets
import signal
import socket
import struct
import sys
import threading
import time

MAX_INIT_LINE = 1024 * 1024
CHAT_ID = re.compile(r"[0-9a-f]{32}")
# How long a keeper has to end what it kept: a little more than it takes itself.
END_WAIT_S = 20
JOIN_WAIT_S = 10
LOOK_AGAIN_S = 0.05
WORKTREE_COMMANDS = (
    "repo_info",
    "list_worktrees",
    "worktree_status",
    "worktree_remove",
    "worktree_ignore",
    "worktree_release",
)

# What the bridge's worktrees.py, files.py and notes.py take from history.py. That one reads Claude
# Code's own records, which a conversation with agy has nothing to do with: here there are none.
REQUEST_ID = re.compile(r"[0-9a-z-]{1,40}")
SESSION_ID = re.compile(r"(?!)")
# bridge.py's: by the notes its bridges keep there of the account's `claude`s, worktrees.py knows
# which locks a stopped Linux left behind.
BASE = os.path.join(os.path.expanduser("~"), ".cache", "cm")
KEEPERS = os.path.join(BASE, "agy")


def config_home():
    return os.devnull


def project_folder(_cwd):
    return os.devnull


def summarize(_folder, _key):
    return None


def write_all(data):
    view = memoryview(data)
    while view:
        view = view[os.write(1, view) :]


def say(message):
    write_all(encode(message) + b"\n")


class Place:
    """Where the keepers of this Linux listen, one socket each, named after its conversation."""

    def __init__(self, chat):
        if not CHAT_ID.fullmatch(chat):
            raise ValueError("no name for a keeper")
        os.makedirs(KEEPERS, mode=0o700, exist_ok=True)
        self.chat, self.path, self.lock = chat, os.path.join(KEEPERS, chat), None

    @contextlib.contextmanager
    def alone(self):
        """Only one at a time ends a keeper or starts one."""
        with open(os.path.join(KEEPERS, "lock"), "wb") as self.lock:
            fcntl.flock(self.lock, fcntl.LOCK_EX)
            yield

    def connect(self, path=None):
        """None when nobody listens there: a keeper that was killed leaves its socket."""
        connection = socket.socket(socket.AF_UNIX)
        try:
            connection.connect(path or self.path)
        except OSError:
            connection.close()
            return None
        return connection

    def is_kept(self):
        """Whether nothing is left to do here: the keeper went as it should, or another window has it."""
        if not os.path.exists(self.path):
            return True
        connection = self.connect()
        if connection is None:
            return False
        with connection:
            return ask_who(connection) is not None

    def listen(self):
        listener = socket.socket(socket.AF_UNIX)
        with contextlib.suppress(FileNotFoundError):
            os.unlink(self.path)
        listener.bind(self.path)
        listener.listen(4)
        return listener

    def clear(self, session):
        """Ends the keeper there may still be of this conversation, under this name or another, and
        whatever one that was killed left running."""
        for entry in os.listdir(KEEPERS):
            path = os.path.join(KEEPERS, entry)
            if not CHAT_ID.fullmatch(entry):
                continue
            connection = self.connect(path)
            if connection is None:
                end_all(lambda chat=entry: marked(chat))
                forget_mode(entry)
                with contextlib.suppress(FileNotFoundError):
                    os.unlink(path)
                continue
            with connection:
                pid = peer_of(connection)
                if entry == self.chat or (session is not None and (ask_who(connection) or {}).get("session") == session):
                    end_keeper(entry, path, pid)
        end_all(lambda: marked(self.chat))


def peer_of(connection):
    packed = connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
    return struct.unpack("3i", packed)[0]


def ask_who(connection):
    """What a keeper says of itself; None from one that is just going, though it can be reached."""
    connection.settimeout(JOIN_WAIT_S)
    with contextlib.suppress(OSError), connection.makefile("rb") as said:
        connection.sendall(encode({"type": "who"}) + b"\n")
        return parsed(said.readline(65536))
    return None


def end_keeper(chat, path, pid):
    """However old the app is that started it: it is told as any program is."""
    known = stat_of(pid)
    if known is None:
        return
    process, until = (pid, known[2]), time.monotonic() + END_WAIT_S
    tell(process, signal.SIGTERM)
    while runs(process) and time.monotonic() < until:
        time.sleep(LOOK_AGAIN_S)
    tell(process, signal.SIGKILL)
    end_all(lambda: marked(chat))
    forget_mode(chat)
    with contextlib.suppress(FileNotFoundError):
        os.unlink(path)


def start_keeper(place, init, run, listener):
    """In a session of its own, with nobody for a parent: neither the end of this program nor that
    of its channel is the keeper's."""
    if os.fork() != 0:
        os.wait()
        return
    os.setsid()
    if os.fork() != 0:
        os._exit(0)
    # Or nobody else would ever have it.
    place.lock.close()
    # Whoever connects is told the process that did this last.
    listener.listen(4)
    nothing = os.open(os.devnull, os.O_RDWR)
    for number in (0, 1, 2):
        os.dup2(nothing, number)
    try:
        adopt_all()
        keeper = Keeper({**init, "chat": place.chat}, run, listener, place.path)
        end_on_signals(keeper.end)
        keeper.serve()
    finally:
        os._exit(1)


def end_on_signals(end):
    """A handler runs on the main thread alone, which waits for the program and does not wake when
    another thread got the signal: what wakes one of its own is a pipe."""
    woken, waker = os.pipe()
    os.set_blocking(waker, False)
    signal.set_wakeup_fd(waker)

    def wait():
        os.read(woken, 1)
        end()

    threading.Thread(target=wait, daemon=True).start()
    for number in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(number, lambda *_: None)


def begin(place, init):
    """A keeper of its own for the conversation. The connection to it."""
    global TAB_FOLDER
    os.chdir(init["cwd"])
    TAB_FOLDER = os.getcwd()
    try:
        folder = folder_to_trust(init)
    except TimeoutError:
        say(failed("worktree", "slow"))
        return None
    if not is_trusted(folder):
        if init.get("trustsFolder") is not True:
            say(failed("not_trusted", folder))
            return None
        try:
            trust(folder)
        except SettingsBroken as error:
            say(failed("settings", "change", str(error)[:MAX_SAID_CHARS]))
            return None
    run = secrets.token_hex(16)
    with place.listen() as listener:
        start_keeper(place, init, run, listener)
    return greeted(place, run, 0)


def greeted(place, run, read):
    connection = place.connect()
    if connection is None:
        return None
    connection.sendall(encode({"type": "join", "protocol": PROTOCOL, "run": run, "read": read}) + b"\n")
    return connection


def is_of(place, run):
    """Whether the keeper there is the one of that run, or nobody could tell."""
    connection = place.connect()
    if run is None or connection is None:
        return True
    with connection:
        return (ask_who(connection) or {}).get("run", run) == run


def answer_alone(init):
    """No program of the conversation runs, and none is started for what the app only asks."""
    global TAB_FOLDER
    os.chdir(init["cwd"])
    TAB_FOLDER = os.getcwd()
    saying = threading.Lock()

    def emit(message):
        with saying, contextlib.suppress(OSError):
            say(message)

    emit({"type": "ready"})
    for line in iter(sys.stdin.buffer.readline, b""):
        command = parsed(line)
        if command is not None:
            try:
                answer_question(emit, command, lambda: False)
            except Exception as error:
                emit({"type": "trouble", "kind": type(error).__name__})
    for change in worktree_changes:
        change.join()


def pass_on(place, connection):
    """What the app says goes to the keeper, on a thread of its own, and what the keeper says to the
    app."""
    threading.Thread(target=pass_to_keeper, args=(connection,), daemon=True).start()
    is_heard = False
    # One that was killed breaks the connection off.
    with contextlib.suppress(ConnectionError):
        # Little at once: the keeper goes by how it is taken whether anybody still reads.
        while data := connection.recv(64 * 1024):
            is_heard = True
            write_all(data)
    return is_heard


def pass_to_keeper(connection):
    while data := sys.stdin.buffer.read1(256 * 1024):
        try:
            connection.sendall(data)
        except OSError:
            # The keeper is gone, which whoever reads from it sees to.
            return
    # The app is gone; the keeper stays.
    os._exit(0)


def converse(init):
    place = Place(init["chat"])
    wants = init.get("wants")
    if wants == "ask":
        answer_alone(init)
        return
    if wants == "join":
        connection = greeted(place, init["run"], init["read"])
    else:
        with place.alone():
            if wants == "end":
                if is_of(place, init.get("run")):
                    place.clear(None)
                say({"type": "ended"})
                return
            place.clear(init.get("session"))
            connection = begin(place, init)
            if connection is None:
                return
    if connection is None or not pass_on(place, connection):
        # Nobody there, or another run's: what the app knew of is over.
        say({"type": "gone"})
    elif not place.is_kept():
        with place.alone():
            # The next one may have begun meanwhile.
            if not place.is_kept():
                end_all(lambda: marked(place.chat))
        say({"type": "gone"})
    elif not os.path.exists(place.path):
        # It took its socket along as it went, and all that it ran.
        say({"type": "ended"})


def only_the_kind(kind, *_):
    """What an error nobody expected leaves on the record: its kind, never what was in it."""
    with contextlib.suppress(OSError):
        print(f"relay: {kind.__name__}", file=sys.stderr, flush=True)


def main():
    sys.excepthook = only_the_kind
    threading.excepthook = lambda failure: only_the_kind(failure.exc_type)
    converse(json.loads(sys.stdin.buffer.readline(MAX_INIT_LINE)))
    # Another thread may be reading what the app says, and would hold up a plain end.
    os._exit(0)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        with contextlib.suppress(OSError):
            say(refused(error))
        os._exit(1)
