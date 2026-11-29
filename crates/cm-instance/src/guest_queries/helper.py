"""Answers the app's frequent questions about this Linux from one process that stays up, so
asking does not start Python each time.

Standard input brings the two scripts first, then the requests. Each script is compiled once
into a namespace of its own, and each request runs that script's own code in a thread of its
own, with standard streams of its own, so a slow listing never holds up a quick question. A
reply carries the request's number, the exit code and both output streams, each cut at the
request's limit the way the app cuts a command's. Nothing else is ever written to standard
output. It ends when standard input does, and on anything it does not understand.

Every header is one line of ASCII words, followed by raw bytes:
    sources <first> <second>           the two scripts
    <number> <query> <limit> <size>    then `size` bytes for the script's standard input
    <number> <code> <cut> <out> <err>  then `out` bytes of output and `err` bytes of errors
"""

import io
import os
import sys
import threading
import traceback

MAX_HEADER = 128
MAX_SOURCE = 1024 * 1024
MAX_INPUT = 4 * 1024 * 1024
MAX_LIMIT = 16 * 1024 * 1024
MAX_NUMBER = 2**64 - 1
MAX_THREADS = 64

incoming = sys.stdin.buffer
outgoing = sys.stdout.buffer
local = threading.local()
replying = threading.Lock()


class Malformed(Exception):
    """The app sent something this helper does not understand."""


class Kept(io.TextIOBase):
    """One stream of a request: its first `limit` bytes, and whether more came."""

    def __init__(self, limit):
        super().__init__()
        self.data = bytearray()
        self.limit = limit
        self.is_cut = False

    def writable(self):
        return True

    def write(self, text):
        data = text.encode("utf-8", "backslashreplace")
        room = self.limit - len(self.data)
        if len(data) > room:
            self.is_cut = True
            data = data[: max(room, 0)]
        self.data += data
        return len(text)


class Routed:
    """A standard stream that is each thread's own: its request's, or a dead end."""

    def __init__(self, name, fallback):
        self.name = name
        self.fallback = fallback

    def __getattr__(self, attribute):
        return getattr(getattr(local, self.name, self.fallback), attribute)


def words(count):
    line = incoming.readline(MAX_HEADER)
    if not line:
        raise EOFError
    found = line[:-1].split(b" ")
    if not line.endswith(b"\n") or len(found) != count:
        raise Malformed("header")
    return found


def number(word, most):
    if not word.isdigit() or len(word) > 20 or int(word) > most:
        raise Malformed("number")
    return int(word)


def exactly(size):
    data = incoming.read(size)
    if len(data) != size:
        raise EOFError
    return data


def load(name, source):
    namespace = {"__name__": name}
    exec(compile(source, "<string>", "exec"), namespace)
    return namespace


def exit_code(code):
    """The status `sys.exit(code)` gives a process."""
    if code is None:
        return 0
    if isinstance(code, int):
        return code & 0xFF
    sys.stderr.write(f"{code}\n")
    return 1


def serve(request, run, limit, data):
    local.stdin = io.StringIO(data.decode("utf-8", "surrogateescape"))
    local.stdout = out = Kept(limit)
    local.stderr = err = Kept(limit)
    code = 0
    try:
        run()
    except SystemExit as stopped:
        code = exit_code(stopped.code)
    except BaseException:
        traceback.print_exc()
        code = 1
    header = f"{request} {code} {int(out.is_cut or err.is_cut)} {len(out.data)} {len(err.data)}\n"
    with replying:
        try:
            outgoing.write(header.encode("ascii"))
            outgoing.write(out.data)
            outgoing.write(err.data)
            outgoing.flush()
        except OSError:
            os._exit(0)


def main():
    found = words(3)
    if found[0] != b"sources":
        raise Malformed("sources")
    sizes = [number(word, MAX_SOURCE) for word in found[1:]]
    first = load("conversation", exactly(sizes[0]).decode("utf-8"))
    second = load("listing", exactly(sizes[1]).decode("utf-8"))
    queries = {
        b"open": lambda: first["main"](["open"]),
        b"list": lambda: second["main"](),
    }
    sys.stdin = Routed("stdin", io.StringIO())
    sys.stdout = Routed("stdout", Kept(0))
    sys.stderr = Routed("stderr", Kept(0))
    while True:
        found = words(4)
        run = queries.get(found[1])
        if run is None:
            raise Malformed("query")
        request = number(found[0], MAX_NUMBER)
        limit = number(found[2], MAX_LIMIT)
        data = exactly(number(found[3], MAX_INPUT))
        if threading.active_count() > MAX_THREADS:
            raise Malformed("too many requests at once")
        threading.Thread(target=serve, args=(request, run, limit, data), daemon=True).start()


try:
    main()
except EOFError:
    os._exit(0)
except Exception:
    traceback.print_exc(file=sys.__stderr__)
    sys.__stderr__.flush()
    os._exit(2)
