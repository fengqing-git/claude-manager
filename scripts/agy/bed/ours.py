"""Our own scripts for agy, put together as `crates/cm-instance/src/agy` does it, for a Linux that begins at /."""
import http.server
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import threading

import pin

INSTANCE = Path("/bed/instance")
AGY, CODEX, BUILDS = INSTANCE / "agy", INSTANCE / "codex", INSTANCE / "builds"
#: One program, joined as `agy_guard_program` does.
GUARD = ("reading.py", "looking.py", "agy_guard.py")
# As `conversations.rs` puts them together.
CONVERSATIONS = [Path("/bed/guest/agy/wire.py"), Path("/bed/guest/agy/masks.py"), AGY / "conversations.py"]
LIBEXEC = "/usr/local/libexec/cm"
LAUNCHER = f"{LIBEXEC}/agy"
SETTINGS = f"{LIBEXEC}/agy-settings"
NOTE = re.search(r'const NOTE: &str =\s+"(.*)";', (CODEX / "files.rs").read_text(encoding="utf-8"))[1].replace("\\n", "\n")


def told(**variables):
    return "".join(f"{name}={shlex.quote(str(value))}\n" for name, value in variables.items())


def text(*paths):
    return "".join(path.read_text(encoding="utf-8") for path in paths)


def release():
    return pin.read((AGY / "release.rs").read_text(encoding="utf-8"))


def install(downloads):
    now = release()
    packages = "\n".join(f"{p.machine} {p.path} {p.bytes} {p.sha512}" for p in now.packages)
    head = told(root="", uid=os.getuid(), version=now.version, downloads=downloads, protocols="=http",
                unpacked=now.unpacked, packages=packages)
    return head + text(CODEX / "common.sh", AGY / "install.sh", CODEX / "pieces.sh", AGY / "unpack.sh")


def files():
    launcher = f"#!/bin/sh\n{NOTE}{told(root='')}{text(AGY / 'agy-launcher')}"

    def python(*paths):
        return f"#!/usr/bin/python3 -IS\n{NOTE}{text(*paths)}"

    lines = [f"{word} {path} 0755 {shlex.quote(content)}\n" for word, path, content in (
        ("put", SETTINGS, python(AGY / "settings.py")), ("put", f"{LIBEXEC}/agy-plugin", python(AGY / "plugin.py")),
        ("put", f"{LIBEXEC}/agy-mcp", f"#!/bin/sh\n{NOTE}{told(root='')}{text(AGY / 'agy-mcp')}"),
        ("put", f"{LIBEXEC}/agy-guard.py", python(*(BUILDS / part for part in GUARD))),
        ("put", f"{LIBEXEC}/agy-guard", f"#!/bin/sh\n{NOTE}{text(BUILDS / 'agy-guard')}"),
        ("put", f"{LIBEXEC}/agy-shell", f"{NOTE}{text(AGY / 'agy-shell')}"),
        ("put", LAUNCHER, launcher), ("offer", "/usr/local/bin/agy", launcher))]
    functions = text(CODEX / "common.sh", CODEX / "files.sh", AGY / "files.sh")
    return f"{told(root='', version=release().version)}{functions}{{\n{''.join(lines)}finish_agy\n}}\n"


def key(what):
    return told(root="", uid=os.getuid(), home=os.environ["HOME"], what=what) + text(AGY / "key.sh")


def sign_in():
    return told(root="") + text(AGY / "sign_in.sh")


def remove(deletes_records):
    head = told(root="", uid=os.getuid(), home=os.environ["HOME"], deletes_records="yes" if deletes_records else "")
    return head + text(CODEX / "common.sh", AGY / "remove.sh")


def ask(word, **given):
    """What `conversations.py` answers, line by line."""
    program = "\n".join(path.read_text(encoding="utf-8") for path in CONVERSATIONS)
    done = subprocess.run(["python3", "-I", "-c", program, word], input=json.dumps(given), capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{word}: {done.stderr}")
    return [json.loads(line) for line in done.stdout.splitlines()]


def launcher(env):
    """A launcher that hands agy this, for a scene that nothing is installed in."""
    os.makedirs(os.path.dirname(LAUNCHER), exist_ok=True)
    with open(LAUNCHER, "w", encoding="utf-8") as file:
        lines = [f"export {name}={shlex.quote(value)}\n" for name, value in env.items()]
        file.write("".join(["#!/bin/sh\n", *lines, 'exec agy "$@"\n']))
    os.chmod(LAUNCHER, 0o755)


def run(script, given=""):
    """The script as the app runs it; its status, and what it said on both ways."""
    done = subprocess.run(["sh", "-c", script], input=given, capture_output=True, text=True)
    return done.returncode, done.stdout, done.stderr


class Download:
    """Google's address on this computer: it has the package under the path it has there."""

    def __init__(self, archive):
        self.sent, lock, data = 0, threading.Lock(), Path(archive)
        path = next(p.path for p in release().packages if p.bytes == data.stat().st_size)
        server_of = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                asked = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
                if self.path != f"/{path}" or not asked:
                    return self.send_error(404)
                first, last = int(asked[1]), int(asked[2])
                self.send_response(206)
                self.send_header("Content-Length", str(last - first + 1))
                self.send_header("Content-Range", f"bytes {first}-{last}/{data.stat().st_size}")
                self.end_headers()
                with data.open("rb") as file:
                    file.seek(first)
                    piece = file.read(last - first + 1)
                for at in range(0, len(piece), 65536):
                    try:
                        went = self.wfile.write(piece[at:at + 65536])
                    except OSError:
                        return None
                    with lock:
                        server_of.sent += went
                return None

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{server.server_port}"
