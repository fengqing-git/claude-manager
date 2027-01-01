"""What stays in Linux with a conversation's `agy acp`, whether the app is connected or not.

Sent after modes.py, just before relay.py, as one program. One keeper has one conversation and
one program. It numbers the lines the program says from 1 and holds each until the app said it has
it, and gives the app's lines to the program, each once. When it holds much that nobody reads, it
stops reading: the program then waits, and goes on where it was once somebody reads again. Nothing is
left out and nothing is ever written down.

The app comes back to the same keeper after a break, with the word only it was told (`run`). One
nobody comes back to for LEASE_S ends the conversation's program, and everything that started.
"""

import collections
import contextlib
import functools
import itertools
import os
import signal
import socket
import subprocess
import threading
import time

LAUNCHER = "/usr/local/libexec/cm/agy"
# Should the keeper be killed, its program does not go on alone.
WITH_KEEPER = ("setpriv", "--pdeathsig", "KILL")
PROTOCOL = 1
LEASE_S = 300
# Below what the app's own log holds, so that a line is never gone there before it was read.
MAX_KEPT_BYTES = 16 * 1024 * 1024
MAX_AGY_LINE = 64 * 1024 * 1024
MAX_BATCH_BYTES = 256 * 1024
MAX_SENT_BYTES = 64 * 1024
MAX_SAID_BYTES = 4096
MAX_SAID_CHARS = 300
# What the program has to end by itself, then once it is told to.
CLOSE_WAIT_S = 2
STOP_WAIT_S = 1
READ_WAIT_S = 2
LAST_WORDS_WAIT_S = 3
TREE_WAIT_S = 15
NOT_INTO_TURN = {"code": -32097, "message": "not into this turn"}


class Kept:
    """The program's lines that the app did not say it has."""

    def __init__(self, changed):
        self.changed = changed
        self.lines = collections.deque()
        self.first, self.size = 1, 0
        self.is_ending = False

    @property
    def last(self):
        return self.first + len(self.lines) - 1

    def add(self, shape, may_wait=True):
        """`shape(number)` is the next line, ready to go out. Waits while there is much already,
        unless the program is to end: it cannot as long as nobody reads what it says. Whoever hears
        that the app has read may not wait for that."""
        with self.changed:
            self.changed.wait_for(lambda: not may_wait or not self.is_full())
            line = shape(self.last + 1)
            self.lines.append(line)
            self.size += len(line)
            self.changed.notify_all()

    def is_full(self):
        return not self.is_ending and self.size >= MAX_KEPT_BYTES

    def has_read(self, number):
        with self.changed:
            while self.lines and self.first <= number:
                self.size -= len(self.lines.popleft())
                self.first += 1
            self.changed.notify_all()

    def after(self, number):
        """Some of the lines after `number`, at least one if there is any."""
        found, size = [], 0
        for line in itertools.islice(self.lines, max(number + 1 - self.first, 0), None):
            if size >= MAX_BATCH_BYTES:
                break
            found.append(line)
            size += len(line)
        return found


class Seat:
    """The app's end while it is connected."""

    def __init__(self, keeper, connection, given):
        self.keeper, self.connection = keeper, connection
        # The last of the program's lines this connection was given.
        self.given = given
        self.sent = 0
        # The keeper's own, each behind the program's line of that number.
        self.words = collections.deque()
        self.is_sending = self.has_last_word = self.is_over = False

    def write(self):
        """Sends what there is, in the order it came, until the connection ends."""
        changed = self.keeper.changed
        with contextlib.suppress(OSError):
            while True:
                with changed:
                    changed.wait_for(self.has_something)
                    if self.is_over:
                        break
                    words = []
                    while self.words and self.words[0][0] <= self.given:
                        words.append(encode(self.words.popleft()[1]) + b"\n")
                    lines = self.keeper.kept.after(self.given)
                    is_last = not words and not lines
                    if is_last:
                        words = [encode(self.keeper.last_word) + b"\n"]
                    self.is_sending = True
                self.send(b"".join(words + lines))
                with changed:
                    self.given += len(lines)
                    self.is_sending = False
                    self.has_last_word = self.has_last_word or is_last
                    changed.notify_all()
        self.close()

    def send(self, data):
        """In pieces that are counted, by which one who reads slowly is told from one who does not."""
        view = memoryview(data)
        while view:
            self.connection.sendall(view[:MAX_SENT_BYTES])
            view = view[MAX_SENT_BYTES:]
            with self.keeper.changed:
                self.sent += 1
                self.keeper.changed.notify_all()

    def has_something(self):
        """The last word comes after everything else."""
        is_behind = self.words or self.given < self.keeper.kept.last
        return self.is_over or is_behind or (self.keeper.last_word is not None and not self.has_last_word)

    def has_all(self):
        return self.has_last_word and not self.words and not self.is_sending

    def close(self):
        with self.keeper.changed:
            self.is_over = True
            self.keeper.changed.notify_all()
        with contextlib.suppress(OSError):
            self.connection.shutdown(socket.SHUT_RDWR)


class AgyTree(OwnTree):
    """The keeper stands in the worktree and holds it, over every break: the relay comes and goes."""

    OWNER = "agy"


class Keeper:
    def __init__(self, init, run, listener, path):
        self.init, self.run, self.listener, self.path = init, run, listener, path
        self.changed = threading.Condition()
        self.kept = Kept(self.changed)
        self.masks = Masks()
        self.tree = AgyTree(os.getcwd())
        self.mode, self.folder = Mode(init["chat"]), os.getcwd()
        self.seat, self.last_word = None, None
        self.spoken = Spoken()
        # What the app wants said only once somebody is there to hear it.
        self.early = []
        # The app's lines the program was given, by their number.
        self.took = 0
        self.agy = self.to_agy = None
        self.waiting = []
        self.said = b""
        self.is_heard = False
        # Nothing is done: whoever writes in the conversation's file now is somebody else. How it
        # was left, once that is known.
        self.is_still, self.left_as, self.moves = False, None, 0
        self.was_written_beside = False
        # The next message is the first of a turn.
        self.is_beginning = False
        self.has_strange_words = False
        self.is_asked, self.is_over = threading.Event(), threading.Event()
        self.left_at = time.monotonic()

    # What the app hears.

    def emit(self, message):
        """To the app if it is there: what it asked for itself is of no use to it later."""
        with self.changed:
            if self.seat is not None:
                self.seat.words.append((0, message))
                self.changed.notify_all()

    def emit_kept(self, message, behind=0):
        """To the app now, or as soon as it is there, once it has the program's line `behind`."""
        with self.changed:
            self.early.append((behind, message))
            if self.seat is not None:
                self.seat.words.append((behind, message))
                self.changed.notify_all()

    # The program.

    def serve(self):
        """From the first line to the last, on the thread that lives as long as the keeper does: the
        program ends with the thread that started it."""
        threading.Thread(target=self.accept, daemon=True).start()
        threading.Thread(target=self.hold_lease, daemon=True).start()
        try:
            self.last_word = self.converse()
        except NoWorktree as error:
            self.last_word = failed("worktree", error.kind, error.said)
        except Exception as error:
            self.last_word = refused(error)
        self.is_over.set()
        with self.changed:
            self.changed.notify_all()
        # It holds its last word, and the lines before it, until the app wants no more or does not
        # come back.
        self.is_asked.wait()
        # The next one may be waiting for the worktree, whoever still reads here.
        with contextlib.suppress(Exception):
            for change in worktree_changes:
                change.join()
        with contextlib.suppress(Exception):
            self.tree.end(TREE_WAIT_S)
        self.until_said()
        forget_mode(self.init["chat"])
        with contextlib.suppress(OSError):
            os.unlink(self.path)
        os._exit(0)

    def converse(self):
        """The last word: how the program ended."""
        wanted, works_in = self.init.get("worktree"), self.init.get("worksIn")
        if isinstance(wanted, dict):
            self.emit_kept({"type": "worktree_opening"})
            opened = self.tree.open(wanted)
            self.emit_kept(opened)
            works_in = opened["path"]
        elif isinstance(works_in, str) and not self.tree.follow(works_in):
            return failed("folder", "gone")
        if self.is_asked.is_set():
            return exited(None, None)
        self.start(works_in if isinstance(works_in, str) else os.getcwd())
        threading.Thread(target=self.wait_to_end, daemon=True).start()
        os.waitid(os.P_PID, self.agy.pid, os.WEXITED | os.WNOWAIT)
        # Its commands may hold on to what it wrote to, and to its worktree.
        end_all(lambda: descendants(os.getpid(), spared=running_gits | clearing))
        code = self.agy.wait()
        self.read_out()
        self.hearing.join(READ_WAIT_S)
        return exited(code, None if self.is_heard else self.last_said())

    def start(self, folder):
        self.folder = folder
        environment = {**os.environ, MARK: self.init["chat"]}
        pipe = subprocess.PIPE
        command = [*WITH_KEEPER, LAUNCHER, "acp"]
        self.agy = subprocess.Popen(
            command, cwd=folder, env=environment, stdin=pipe, stdout=pipe, stderr=pipe, bufsize=0
        )
        threading.Thread(target=reap_adopted, args=(self.is_own,), daemon=True).start()
        self.reading = threading.Thread(target=self.read, daemon=True)
        self.hearing = threading.Thread(target=self.hear_errors, daemon=True)
        self.reading.start()
        self.hearing.start()
        self.emit_kept({"type": "started"})
        with self.changed:
            self.to_agy = Outbox(self.write_to_agy, bytes)
            for line in self.waiting:
                self.to_agy.put(line)
            self.waiting.clear()

    def is_own(self, pid):
        return pid == self.agy.pid or pid in running_gits or pid in clearing

    def write_to_agy(self, data):
        view = memoryview(data)
        while view:
            view = view[self.agy.stdin.write(view) :]

    def read(self):
        with os.fdopen(os.dup(self.agy.stdout.fileno()), "rb", buffering=1024 * 1024) as output:
            while line := output.readline(MAX_AGY_LINE):
                size = len(line)
                while line and not line.endswith(b"\n"):
                    line = output.readline(MAX_AGY_LINE)
                    size += len(line)
                if line:
                    self.is_heard = True
                self.kept.add(functools.partial(self.heard, line, size))
                self.moved()

    def heard(self, line, size, number):
        """A turn is over once the app is to hear that it is."""
        self.spoken.answered(line)
        return self.shaped(line, size, number)

    def shaped(self, line, size, number):
        if size == len(line):
            with contextlib.suppress(Exception):
                return numbered(number, self.masks.hide(line.rstrip(b"\r\n")))
        # Too long to be held, cut off as the program ended, or not to be searched for the key: the
        # app hears how much it was.
        return encode({"type": "dropped", "n": number, "bytes": size}) + b"\n"

    def read_out(self):
        """What the ended program still said: the app may be slow to take it. Something that does
        not end may hold on to where it wrote."""
        is_moving = True
        while self.reading.is_alive() and is_moving:
            was_full, last = self.kept.is_full(), self.kept.last
            self.reading.join(READ_WAIT_S)
            is_moving = was_full or self.kept.is_full() or self.kept.last != last

    def hear_errors(self):
        """Only the end is kept, for when it cannot start; it is never logged."""
        while piece := self.agy.stderr.read(65536):
            self.said = (self.said + piece)[-MAX_SAID_BYTES:]

    def last_said(self):
        lines = self.masks.hide(self.said).decode("utf-8", "replace").splitlines()
        lines = [UNPRINTABLE.sub(" ", line).strip() for line in lines]
        return next((line[:MAX_SAID_CHARS] for line in reversed(lines) if line), None)

    def end(self):
        """The app wants no more of it."""
        self.is_asked.set()
        with self.changed:
            self.kept.is_ending = True
            self.changed.notify_all()
        self.tree.stop_adding()

    def wait_to_end(self):
        """Closing its input ends the program and the commands it runs. One that does not listen is
        told, then killed."""
        self.is_asked.wait()
        self.to_agy.drain(STOP_WAIT_S)
        for wait, act in (
            (CLOSE_WAIT_S, self.agy.stdin.close),
            (STOP_WAIT_S, lambda: self.agy.send_signal(signal.SIGTERM)),
            (STOP_WAIT_S, lambda: self.agy.send_signal(signal.SIGKILL)),
        ):
            with contextlib.suppress(OSError):
                act()
            time.sleep(wait)

    def until_said(self):
        """Whoever still reads gets the rest."""

        def is_done():
            return self.seat is None or self.seat.has_all()

        with self.changed:
            while not is_done():
                sent = self.seat.sent
                if not self.changed.wait_for(
                    lambda sent=sent: is_done() or self.seat.sent != sent, LAST_WORDS_WAIT_S
                ):
                    break

    # The app's end.

    def hold_lease(self):
        while not self.is_asked.is_set():
            with self.changed:
                left = LEASE_S if self.seat is not None else self.left_at + LEASE_S - time.monotonic()
                if left <= 0:
                    break
                self.changed.wait(min(left, LEASE_S) + 0.01)
        self.end()

    def accept(self):
        while True:
            connection, _ = self.listener.accept()
            threading.Thread(target=self.listen, args=(connection,), daemon=True).start()

    def listen(self, connection):
        with contextlib.suppress(OSError, ValueError), connection, connection.makefile("rb") as said:
            hello = parsed(said.readline(65536)) or {}
            if hello.get("type") == "who":
                connection.sendall(encode({"session": self.init.get("session"), "run": self.run}) + b"\n")
                return
            if hello.get("run") != self.run or hello.get("protocol") != PROTOCOL:
                return
            seat = self.take_seat(connection, hello["read"])
            try:
                joiner = Joiner()
                for line in said:
                    # Half a line is no line: it is said again by whoever comes back.
                    if not line.endswith(b"\n"):
                        break
                    self.take(line, joiner)
            finally:
                self.leave_seat(seat)

    def take_seat(self, connection, read):
        """The latest who comes is the app: a connection that broke may look open for a while."""
        self.kept.has_read(read)
        with self.changed:
            earlier, seat = self.seat, Seat(self, connection, min(read, self.kept.last))
            joined = {"type": "joined", "run": self.run, "took": self.took, "protocol": PROTOCOL}
            seat.words.extend([(0, joined), *self.early])
            self.seat = seat
        if earlier is not None:
            earlier.close()
        threading.Thread(target=seat.write, daemon=True).start()
        return seat

    def leave_seat(self, seat):
        seat.close()
        with self.changed:
            if self.seat is seat:
                self.seat, self.left_at = None, time.monotonic()
                self.changed.notify_all()

    def take(self, line, joiner):
        if not line.startswith(b"{"):
            whole = joiner.take(line[:-1])
            if whole is not None:
                self.pass_on(*whole)
            return
        command = parsed(line)
        if command is not None:
            try:
                self.obey(command)
            except Exception as error:
                # One odd line must not end the conversation, and is told of by its kind alone.
                self.emit({"type": "trouble", "kind": type(error).__name__})

    def pass_on(self, number, line):
        """Each once, whatever is said again after a break; one after a gap is not taken at all."""
        with self.changed:
            if number <= self.took:
                return
            if self.has_strange_words:
                return
            if number != self.took + 1:
                raise ValueError("a line is missing")
            message = parsed(line) or {}
            is_message = message.get("method") == "session/prompt"
            # The app says a message into a turn of which it did not hear yet that it is over.
            begins = self.is_beginning or (is_message and not self.spoken.asked)
            if self.is_for_another(is_message, begins):
                # Not taken: another program is to have it, which knows them. How the turn before
                # it ended is heard first.
                self.has_strange_words = True
                self.emit_kept({"type": "stale"}, behind=self.kept.last)
                return
            self.is_still = False
            self.moved()
            self.mode.heard(line)
            self.took = number
            if is_message and not begins and self.is_in_terminal():
                # Whoever speaks there next does so over what is said here, and knows nothing of it.
                # Refused as agy would, it waits in the app until the turn is over.
                answer = encode({"jsonrpc": "2.0", "id": message.get("id"), "error": NOT_INTO_TURN})
            else:
                answer = self.mode.answered_here(line, self.folder)
            if answer is not None:
                self.kept.add(functools.partial(self.shaped, answer, len(answer)), may_wait=False)
            else:
                self.is_beginning = self.is_beginning and not is_message
                self.spoken.passed_on(message)
                if self.to_agy is None:
                    self.waiting.append(line + b"\n")
                else:
                    self.to_agy.put(line + b"\n", is_urgent=True)
            if self.seat is not None:
                self.seat.words.append((0, {"type": "took", "n": number}))
            self.changed.notify_all()

    def is_for_another(self, is_message, begins):
        """Whether somebody else went on with the conversation, or may at any time."""
        if self.is_written_beside() or (begins and self.is_in_terminal()):
            return True
        return is_message and not self.spoken.is_known(begins)

    def is_written_beside(self):
        """Whether another program wrote in the conversation while nothing was done in it."""
        with self.changed:
            if self.left_as is not None and not self.left_as.is_as_it_was():
                self.was_written_beside = True
            return self.was_written_beside

    def is_in_terminal(self):
        """Whether somebody has the conversation open there, who may have said nothing yet."""
        agy = self.agy
        return is_in_terminal(self.init.get("session"), lambda pid: agy is not None and pid == agy.pid)

    def stands_still(self):
        with self.changed:
            self.is_still = True
            if self.left_as is None:
                self.moved()

    def moved(self):
        """Something was said, either way."""
        with self.changed:
            # agy may say something by itself, of which that is forgotten.
            self.is_written_beside()
            self.left_as, self.moves = None, self.moves + 1
            if self.is_still:
                look = threading.Timer(SETTLE_S, self.look_at_file, (self.moves,))
                look.daemon = True
                look.start()

    def look_at_file(self, moves):
        if self.moves != moves:
            return
        now = Written(self.init.get("session"))
        with self.changed:
            if self.moves == moves:
                self.left_as = now

    def obey(self, command):
        kind = command.get("type")
        if kind == "read":
            self.kept.has_read(command["n"])
        elif kind == "end":
            self.end()
        elif kind == "session":
            # By this the next one knows that it is this conversation's.
            self.init["session"] = command["id"]
            self.mode.write(command["id"])
        elif kind == "turn":
            self.is_beginning = command.get("begins") is True
            self.tree.hold_again()
        elif kind == "still":
            self.stands_still()
        else:
            answer_question(self.emit, command, self.way_out(command))

    def way_out(self, command):
        """What a removal or a release waits for: that whoever is in the worktree for the tab is gone.
        With `wait` the tab closes. Then the program ends, and the keeper steps out."""
        is_own = command.get("wait") is True and command.get("path") == self.tree.path
        return self.step_out if is_own else lambda: False

    def step_out(self):
        self.end()
        self.is_over.wait(GONE_TIMEOUT_S)
        self.tree.leave()


def answer_question(emit, command, way_out):
    """What the app asks about the folder the conversation works in, whoever is there to say it."""
    kind = command.get("type")
    if kind == "list_files":
        start_file_list(emit, command)
    elif kind in ("notes_folder", "notes_member"):
        answer_notes(emit, command)
    elif kind in WORKTREE_COMMANDS:
        start_worktree(emit, command, way_out, lambda: (None, None))


def failed(reason, message, said=None):
    return {"type": "failed", "reason": reason, "message": message, "said": said}


def refused(error):
    """What nobody expected, such as a full disk: its kind and the system's words, never a name."""
    return failed("refused", type(error).__name__, getattr(error, "strerror", None))


def exited(code, said):
    return {"type": "exited", "code": code, "said": said}
