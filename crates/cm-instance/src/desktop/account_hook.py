"""Claude Manager's SessionStart hook in Claude Desktop's Code tab: which account Claude Desktop
is signed in with, as it tells the Claude Code it starts.

Only the address and the time are kept, in a file of the user's that Claude Manager reads
(`crates/cm-instance/src/account.rs`); from a Claude Desktop that works with an API instead of
an account, only the time, in another (`account/engines.py`). Nothing else of the environment or
the event is read. Links are never followed. Whatever happens, the hook prints nothing and
exits 0.
"""

import json
import time

FOLDER = (".local", "state", "claude-manager")
NAME = "desktop-account.json"
# What Claude Desktop calls itself while it works with an API: it has no account to name.
API_ENTRYPOINT = "claude-desktop-3p"
API_NAME = "desktop-api.json"


def open_folder(home):
    """The folder the record is kept in, made where it is missing; each step a real folder."""
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC
    folder = os.open(home, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    for name in FOLDER:
        try:
            try:
                os.mkdir(name, 0o700, dir_fd=folder)
            except FileExistsError:
                pass
            inner = os.open(name, flags, dir_fd=folder)
        finally:
            os.close(folder)
        folder = inner
    return folder


def record(home, name, found):
    folder = open_folder(home)
    try:
        temporary = ".%s.%s.tmp" % (name, os.urandom(8).hex())
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
        descriptor = os.open(temporary, flags, 0o600, dir_fd=folder)
        try:
            line = json.dumps({"v": 1, **found, "at": int(time.time() * 1000)}) + "\n"
            os.write(descriptor, line.encode("ascii"))
        finally:
            os.close(descriptor)
        os.rename(temporary, name, src_dir_fd=folder, dst_dir_fd=folder)
    finally:
        os.close(folder)


def main():
    try:
        email = session_desktop(os.environ)
        if email is not None:
            name, found = NAME, {"email": email}
        elif os.environ.get("CLAUDE_CODE_ENTRYPOINT") == API_ENTRYPOINT:
            name, found = API_NAME, {}
        else:
            return
        import pwd

        record(pwd.getpwuid(os.getuid()).pw_dir, name, found)
    except BaseException:
        pass


if __name__ == "__main__":
    main()
    os._exit(0)
