"""What the app asks of agy's conversations that it does not have open itself: which there are, what was
said in one, whether anybody has it open, and to delete one with all that is left of it.

Run as the account's user behind wire.py and masks.py, as one program, with one word and a JSON object
on standard input. It answers with a JSON object a line, the last with `isDone`, or `problem` where it
could not. Lines of agy's own go through as they are, but for the key.

  look   which there are, by agy itself; nothing is started where nothing changed since `mark`
  past   all that was said in `conversation`, unless that still is what it was at `stamp`; one that was
         too long at the stamp `tooLong` and has it still is not told either
  open   who has `conversation` open, but for those who only read it here
  fork   makes one of its own of `conversation`, up to and with the turn that `step` is of, or of all of it;
         none where that step is newer than `by`
  clean  deletes `conversation` with its subagents', and what agy's own command leaves of them

agy runs the hooks and the servers of the folder a conversation is opened in, and asks nobody: here it
is given a folder of its own, where there are none. Only a fork is made in `cwd`, that of the one it is
made from, for it stays in the folder it is made in.
"""

import contextlib
import datetime
import fcntl
import hashlib
import json
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time

LAUNCHER = "/usr/local/libexec/cm/agy"
CLI = os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-cli")
STEP = re.compile(r"step-([0-9]+)")
ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
CLIENT = {
    "protocolVersion": 1,
    "clientInfo": {"name": "claude-manager", "title": "Claude Manager", "version": "1"},
    "clientCapabilities": {"fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False},
}
# The app reads no more of an answer than a little above this.
MOST_TOLD = 60 * 1024 * 1024
MOST_LISTED = 5000
HEAD = 256 * 1024
LONGEST_LINE = 32 * 1024 * 1024
LONGEST_WORDS = 16 * 1024
CLEAN_S = 60
TIDY_S = 20
# Set for each agy that is started here.
READS = "CM_AGY_READS"
END_S = 5
# What agy's log of a terminal has of each message: no name of the conversation stands there.
TYPED = b"HandleUserInput called with text"
ASKED = re.compile(r"<USER_REQUEST>\n?(.*?)\n?</USER_REQUEST>", re.S)


class Problem(Exception):
    """`what` is for the app, `why` for its log: neither has anything of the person's."""

    def __init__(self, what, why=""):
        super().__init__(what)
        self.what, self.why = what, why


def tell(message):
    sys.stdout.buffer.write(json.dumps(message).encode() + b"\n")


class Agy:
    """An `agy acp` to ask, for as long as this program has."""

    def __init__(self):
        self.program = subprocess.Popen(
            [LAUNCHER, "acp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, cwd=CLI,
            env={**os.environ, READS: "1"},
        )
        self.number = 0

    def __enter__(self):
        self.ask("initialize", CLIENT)
        return self

    def __exit__(self, *_):
        with contextlib.suppress(OSError):
            self.program.stdin.close()
        try:
            self.program.wait(END_S)
        except BaseException as why:
            self.program.kill()
            self.program.wait()
            if not isinstance(why, subprocess.TimeoutExpired):
                raise

    def send(self, message):
        try:
            self.program.stdin.write(json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n")
            self.program.stdin.flush()
        except OSError:
            raise Problem("ended") from None

    def ask(self, method, params, hear=lambda line, message: None):
        """The answer. `hear` gets each line agy says before that."""
        self.number += 1
        self.send({"id": self.number, "method": method, "params": params})
        for line in self.program.stdout:
            message = parsed(line)
            if message is None:
                continue
            if "method" not in message:
                if message.get("id") != self.number:
                    continue
                if "error" in message:
                    error = message["error"] if isinstance(message["error"], dict) else {}
                    raise Problem("refused", f"{method}: {error.get('code')}")
                return message.get("result") or {}
            if "id" in message:
                # Nothing is asked of anybody here.
                self.send({"id": message["id"], "error": {"code": -32601, "message": "not here"}})
            else:
                hear(line, message)
        raise Problem("ended", method)


def database(name):
    return f"{CLI}/conversations/{name}.db"


def brain(name):
    return f"{CLI}/brain/{name}"


def transcript(name):
    return f"{brain(name)}/.system_generated/logs/transcript.jsonl"


def standing(path):
    try:
        info = os.stat(path)
    except OSError:
        return ""
    return f"{info.st_size}.{info.st_mtime_ns}" if info.st_size else ""


def stamp(name):
    """Another one once anybody said something in it; opening it alone leaves it."""
    return f"{standing(database(name))}/{standing(database(name) + '-wal')}"


def is_there(path):
    """Only what is known to be gone is not: whoever is told so forgets it."""
    try:
        os.lstat(path)
    except FileNotFoundError:
        above = os.path.dirname(path)
        while not os.path.lexists(above):
            above = os.path.dirname(above)
        if os.path.isdir(above):
            return False
        raise Problem("unreadable", "a link that leads nowhere") from None
    except OSError as error:
        raise Problem("unreadable", str(error.strerror)) from None
    return True


def kept():
    """The names of the conversations there are, those of subagents too."""
    folder = f"{CLI}/conversations"
    if not is_there(folder):
        return []
    try:
        names = [name.removesuffix(".db") for name in os.listdir(folder) if name.endswith(".db")]
    except OSError as error:
        raise Problem("unreadable", str(error.strerror)) from None
    return sorted(name for name in names if ID.fullmatch(name))


def steps(name, most=None):
    """agy's own record of a conversation's steps, which it documents nowhere: one that is written in
    another way gives none. `most`: of so many bytes from its beginning."""
    with contextlib.suppress(OSError), open(transcript(name), "rb") as file:
        read = 0
        while line := file.readline(LONGEST_LINE):
            read += len(line)
            step = parsed(line)
            if step is not None and isinstance(step.get("step_index"), int) and isinstance(step.get("created_at"), str):
                yield step
            if most is not None and read >= most:
                return


def as_they_stand(rows):
    """Of rows that begin with their numbers, those that nobody took back: whoever goes back in a terminal
    goes on writing behind all there is, from the number they went back to."""
    left = []
    for row in rows:
        while left and left[-1][0] >= row[0]:
            left.pop()
        left.append(row)
    return left


def times(name):
    """Each step's number, when it was, and whether the person said it."""
    return [[step["step_index"], step["created_at"], words_of(step) is not None] for step in steps(name)]


def is_another(rows, step, given):
    """Whether that step was written, or taken back, later than `by`, when whoever goes back to it had it already:
    somebody went back in a terminal since, and on from there with the same numbers. `now` is by the clock that
    `by` is of."""
    if given.get("by") is None or all(number != step for number, *_ in rows):
        return False
    left = as_they_stand(rows)
    at = next((at for number, at, _ in left if number == step), left[-1][1])
    is_ahead_by = max(0, time.time() - given["now"])
    with contextlib.suppress(TypeError, ValueError):
        # Before 3.11 Python reads no `Z`.
        at = datetime.datetime.fromisoformat(str(at).replace("Z", "+00:00"))
        return at.timestamp() > given["by"] + is_ahead_by
    return False


def spoken_in(name):
    """When somebody last was, for one that agy does not say it of."""
    with contextlib.suppress(OSError):
        times = [os.stat(database(name) + end).st_mtime for end in ("", "-wal") if standing(database(name) + end)]
        if times:
            return datetime.datetime.fromtimestamp(max(times), datetime.timezone.utc).isoformat()
    return None


def words_of(step):
    """What the person said in it, without what agy wrote around that."""
    if step.get("type") != "USER_INPUT" or not isinstance(step.get("content"), str):
        return None
    asked = ASKED.search(step["content"])
    return asked[1] if asked else step["content"]


def look(given):
    names = kept()
    seen = hashlib.sha256("\n".join(f"{name} {stamp(name)}" for name in names).encode()).hexdigest()
    if seen == given.get("mark"):
        return tell({"mark": seen, "isSame": True})
    listed = []
    if names:
        with Agy() as agy:
            cursor = None
            while len(listed) < MOST_LISTED:
                page = agy.ask("session/list", {"cursor": cursor} if cursor else {})
                listed += [one for one in page.get("sessions") or [] if isinstance(one, dict)]
                cursor = page.get("nextCursor")
                if not cursor:
                    break
    masks = Masks()
    masks.look()
    for one in listed[:MOST_LISTED]:
        name = one.get("sessionId")
        if not isinstance(name, str) or not ID.fullmatch(name):
            continue
        rows = [(step["step_index"], step["created_at"], words_of(step)) for step in steps(name, HEAD)]
        began = rows[0][1] if rows else None
        first = next((words for _, _, words in as_they_stand(rows) if words is not None), None)
        # What is only shown has no key; what was said keeps its words, for it is known by them.
        title, first = masks.hidden(one.get("title")), masks.hidden(first)
        tell({
            "conversation": name, "cwd": one.get("cwd"), "title": title,
            "updatedAt": one.get("updatedAt") or spoken_in(name), "createdAt": began,
            "words": first and first[:LONGEST_WORDS], "stamp": stamp(name),
        })
    return tell({"mark": seen, "there": names})


def past(given):
    name = given["conversation"]
    if not is_there(database(name)):
        raise Problem("missing")
    now = stamp(name)
    # Nothing less will do: who goes back in a terminal and leaves without a word is nowhere in agy's record.
    if now == given.get("stamp"):
        return tell({"stamp": now, "isSame": True})
    if now == given.get("tooLong"):
        raise Problem("tooLong", now)
    masks, told = Masks(), 0

    def hear(line, message):
        nonlocal told
        if message["method"] != "session/update":
            return
        line = masks.hide(line).rstrip(b"\n") + b"\n"
        told += len(line)
        if told > MOST_TOLD:
            raise Problem("tooLong", now)
        sys.stdout.buffer.write(line)

    with Agy() as agy:
        agy.ask("session/load", {"sessionId": name, "cwd": CLI, "mcpServers": []}, hear)
    return tell({"steps": as_they_stand(times(name)), "stamp": now})


def holders(path):
    """The programs of the person's that have the file open."""
    found = set()
    with contextlib.suppress(OSError):
        here = os.stat(path)
        for pid in filter(str.isdigit, os.listdir("/proc")):
            with contextlib.suppress(OSError):
                for number in os.listdir(f"/proc/{pid}/fd"):
                    with contextlib.suppress(OSError):
                        there = os.stat(f"/proc/{pid}/fd/{number}")
                        if (there.st_dev, there.st_ino) == (here.st_dev, here.st_ino):
                            found.add(pid)
    return found


def only_reads(pid):
    with contextlib.suppress(OSError), open(f"/proc/{pid}/environ", "rb") as file:
        return f"{READS}=1".encode() in file.read().split(b"\0")
    return False


def who_has(name):
    """agy in a terminal locks a file of the conversation's while it has it open, and `agy acp` does not: it is
    known by the file it has open, which it closes once it was idle for half a minute (the scene `idleopen`)."""
    lock, in_terminal = f"{CLI}/presence/{name}.lock", False
    with contextlib.suppress(FileNotFoundError), open(lock, "rb") as file:
        try:
            fcntl.flock(file, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except BlockingIOError:
            in_terminal = True
    others = holders(database(name))
    if in_terminal and others:
        others -= holders(lock)
    return {"inTerminal": in_terminal, "elsewhere": bool(others), "others": others}


def open_now(given):
    has = who_has(given["conversation"])
    others = [pid for pid in has["others"] if not only_reads(pid)]
    return tell({"inTerminal": has["inTerminal"], "elsewhere": bool(others)})


def fork(given):
    """By a program of its own, which ends: whoever opens the new one is alone with it."""
    name, step = given["conversation"], given.get("step")
    if not is_there(database(name)):
        raise Problem("missing")
    if who_has(name)["inTerminal"]:
        raise Problem("inTerminal")
    asked = {"sessionId": name, "cwd": given["cwd"], "mcpServers": []}
    if step is not None:
        # Anywhere else than in these nested objects it is ignored without a word, and all is copied.
        asked["_meta"] = {"jetbrains": {"air": {"fork": {"messageId": f"step-{step}"}}}}
    last, most = -1, step
    if step is not None:
        rows = times(name)
        if is_another(rows, step, given):
            raise Problem("changed")
        persons = [number for number, _, is_persons in as_they_stand(rows) if is_persons]
        if persons:
            # A copy goes on to the end of the turn: an error that ended it has a step of its own.
            most = next((number for number in persons if number > step), None)

    def hear(_, message):
        nonlocal last
        update = (message.get("params") or {}).get("update") or {}
        number = STEP.fullmatch(str(update.get("messageId")))
        last = max(last, int(number[1]) if number else -1)

    # What is left of its time is for taking back what it made.
    signal.alarm(max(1, int(given.get("seconds") or 60) - TIDY_S))
    made = None
    try:
        with Agy() as agy:
            called = agy.ask("session/fork", asked).get("sessionId")
            if not isinstance(called, str) or not ID.fullmatch(called) or called == name:
                raise Problem("refused", "session/fork: no name")
            made = called
            if step is not None:
                agy.ask("session/load", {"sessionId": made, "cwd": CLI, "mcpServers": []}, hear)
        if most is not None and last > most:
            # It has what came of the next message, too.
            raise Problem("refused", "session/fork: too much")
        tell({"fork": made})
        sys.stdout.flush()
    except BaseException:
        # Nobody was told what it is called, and it would stay in the list.
        signal.alarm(TIDY_S)
        if made is not None:
            with contextlib.suppress(Problem, OSError):
                clean({"conversation": made}, is_told=False)
        raise


def family(name):
    """It and its subagents', and theirs; it is the last of them."""
    found, asked = [name], [name]
    while asked:
        folder = f"{brain(asked.pop())}/.system_generated/subagents"
        with contextlib.suppress(FileNotFoundError):
            children = {child.removesuffix(".json") for child in os.listdir(folder)}
            children = sorted(child for child in children if ID.fullmatch(child) and child not in found)
            found += children
            asked += children
    return found[1:] + found[:1]


def remove(path):
    if os.path.islink(path) or not os.path.isdir(path):
        with contextlib.suppress(FileNotFoundError):
            os.unlink(path)
    else:
        shutil.rmtree(path)


def replace(path, data):
    """In one step, with the rights it had."""
    with tempfile.NamedTemporaryFile(dir=os.path.dirname(path), prefix=".cm-", delete=False) as file:
        try:
            file.write(data)
            file.flush()
            shutil.copymode(path, file.name)
            os.replace(file.name, path)
        except BaseException:
            os.unlink(file.name)
            raise


def without(value, names):
    """A cache of agy's without what it has of these."""

    def is_of(one):
        parts = one.values() if isinstance(one, dict) else [one]
        return any(isinstance(part, str) and part in names for part in parts)

    if isinstance(value, dict):
        return {name: without(one, names) for name, one in value.items() if name not in names and not is_of(one)}
    if isinstance(value, list):
        return [without(one, names) for one in value if not is_of(one)]
    return value


def forget_in_caches(names):
    for name in os.listdir(f"{CLI}/cache") if os.path.isdir(f"{CLI}/cache") else ():
        path = f"{CLI}/cache/{name}"
        if not name.endswith(".json") or not os.path.isfile(path):
            continue
        with open(path, "rb") as file:
            data = file.read()
        if not any(one.encode() in data for one in names):
            continue
        try:
            left = json.dumps(without(json.loads(data), names)).encode()
        except ValueError:
            left = b""
        if left and not any(one.encode() in left for one in names):
            replace(path, left)
        else:
            # It is made anew.
            os.unlink(path)


def forget_typed(names):
    """Every line typed in a terminal is in one file. The first of a conversation is there twice: once
    from before it had a name."""
    path = f"{CLI}/history.jsonl"
    while os.path.isfile(path):
        with open(path, "rb") as file:
            lines = file.read().splitlines(True)
        read = [parsed(line) or {} for line in lines]
        # The words of one with a name, and when they were typed.
        named = {(one.get("display"), one.get("timestamp")) for one in read if one.get("conversationId") in names}
        left = [line for line, one in zip(lines, read) if one.get("conversationId") not in names and (
            "conversationId" in one or (one.get("display"), one.get("timestamp")) not in named)]
        if len(left) == len(lines):
            return
        # Somebody may be typing.
        if os.path.getsize(path) == sum(map(len, lines)):
            replace(path, b"".join(left))


def forget_in_logs(names):
    """Whoever writes one goes on where they were: only the letters go."""
    folder = f"{CLI}/log"
    for name in os.listdir(folder) if os.path.isdir(folder) else ():
        path = f"{folder}/{name}"
        if os.path.islink(path) or not os.path.isfile(path):
            continue
        with open(path, "r+b") as file:
            lines = file.read().splitlines(True)
            if not any(one.encode() in line for line in lines for one in names):
                continue
            at = 0
            for line in lines:
                if TYPED in line or any(one.encode() in line for one in names):
                    file.seek(at)
                    file.write(b" " * len(line.rstrip(b"\r\n")))
                at += len(line)


def forget_in_summaries(names):
    """The list has the rows no more, but its file still has the pages they were in, and so has its
    journal while somebody uses it: both are written anew."""
    path = f"{CLI}/conversation_summaries.db"
    if not os.path.isfile(path):
        return
    for part in (path, f"{path}-wal"):
        with contextlib.suppress(FileNotFoundError), open(part, "rb") as file:
            if any(one.encode() in file.read() for one in names):
                break
    else:
        return
    # In use just now, it is written anew after the next one that is deleted.
    with contextlib.suppress(sqlite3.Error), contextlib.closing(sqlite3.connect(path, timeout=5)) as summaries:
        summaries.execute("VACUUM")
        summaries.execute("PRAGMA wal_checkpoint(TRUNCATE)")


def clean(given, is_told=True):
    name = given["conversation"]
    has = who_has(name)
    if has["inTerminal"] or has["elsewhere"]:
        raise Problem("inTerminal" if has["inTerminal"] else "open")
    names = family(name)
    has_database, has_brain = is_there(database(name)), is_there(brain(name))
    if has_database:
        try:
            # Its status is 0 for one that it left alone too.
            subprocess.run([LAUNCHER, "conversations", "clean", "--yes", name], stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=CLI, timeout=CLEAN_S)
        except subprocess.TimeoutExpired:
            raise Problem("ended", "clean") from None
        if is_there(database(name)):
            raise Problem("inTerminal" if who_has(name)["inTerminal"] else "kept")
    forget_in_caches(names)
    forget_typed(names)
    forget_in_logs(names)
    forget_in_summaries(names)
    for folder in os.listdir(CLI) if os.path.isdir(CLI) else ():
        # What is in a worktree may be nowhere else, and the brains go last.
        if folder in ("brain", "worktrees") or not os.path.isdir(f"{CLI}/{folder}"):
            continue
        for found in os.listdir(f"{CLI}/{folder}"):
            if any(found.startswith(one) for one in names):
                remove(f"{CLI}/{folder}/{found}")
    # That of its own tells which the subagents' are: were this cut off, the next one knows them.
    for one in names:
        remove(brain(one))
    return tell({"wasThere": has_database or has_brain}) if is_told else None


def too_late(*_):
    raise Problem("ended", "it took too long")


WORDS = {"look": look, "past": past, "open": open_now, "fork": fork, "clean": clean}


def main():
    given = json.loads(sys.stdin.buffer.read() or b"{}")
    if not ID.fullmatch(given.get("conversation", "0" * 8 + "-0000" * 3 + "-" + "0" * 12)):
        raise Problem("missing")
    signal.signal(signal.SIGALRM, too_late)
    signal.alarm(int(given.get("seconds") or 60))
    WORDS[sys.argv[1]](given)


if __name__ == "__main__":
    try:
        main()
        tell({"isDone": True})
    except Problem as problem:
        tell({"problem": problem.what, "why": problem.why})
    except OSError as error:
        tell({"problem": "failed", "why": error.strerror or type(error).__name__})
    sys.stdout.flush()
