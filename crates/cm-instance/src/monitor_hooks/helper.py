"""Claude Manager's monitoring files inside Linux, for a team-managed seat.

Two files belong to root and run for every Claude Code session on this Linux: the hook
script and the managed settings drop-in that names it and enables the chat plugin `cm` from
its marketplace folder. A root-owned marker tells `cm` the seat is monitored. The hook and
`cm` append to an event file the user owns, which `follow` reads back. Every operation
answers on stdout:

  status   (user)  one JSON line: each root file's state, the marketplace folder's digest (null
                   unless it is just what an install leaves) and who Claude Code is signed in as;
                   where Claude Desktop recorded an account, that one too and what Claude Code
                   itself signs in with
  install  (root)  reads {"hook", "settings", "marketplace"} on stdin; brings the marketplace
                   folder up to date, then writes the marker and both files atomically
  remove   (root)  deletes the marker and both files, and their folders once empty; the
                   marketplace folder stays, as the chat view uses it on organization accounts
  clear    (user)  stops the follower and deletes the event file and the renewal reminder
  renewal  (user)  writes the JSON object on stdin as the renewal reminder `cm` shows in Claude
                   Code (`renewal.json` beside the event file, 0600), or deletes it for no input
  follow   (user)  `follow <inode> <offset>`: the event file's lines from that point on, as
                   "L <inode> <end offset> <line>", "P <inode> <offset>" when the position
                   moves on its own, and "K" every few seconds so a closed channel is noticed

Links are never followed, root files are replaced with rename(2), the marketplace folder is
replaced as `bridge.py` replaces it (under the same lock), and the event file is emptied once
it has been read, under the lock the hook takes before appending. One follower
reads the file at a time: a new one writes its token to `monitor-follower` and waits for the
lock on `monitor-follower.lock`, which the one before lets go once it sees another token.
"""

import hashlib
import itertools
import json
import os
import secrets
import shutil
import stat
import sys
import tempfile
import time

HOOK = "/usr/local/libexec/cm/monitor-hook"
SETTINGS = "/etc/claude-code/managed-settings.d/50-claude-manager-monitoring.json"
MARKER = "/etc/claude-manager/monitored"
MARKER_CONTENT = b'{"v":1}'
MARKETPLACE = "/usr/local/share/cm/marketplace"
OWN_FOLDERS = (
    "/usr/local/libexec/cm",
    "/etc/claude-code",
    "/etc/claude-code/managed-settings.d",
    "/etc/claude-manager",
)
# Removed along with the files, when nothing else is left in them.
EMPTIED_FOLDERS = ("/etc/claude-code/managed-settings.d", "/etc/claude-code", "/etc/claude-manager")
# Who the files and folders this writes belong to (uid, gid).
OWNER = (0, 0)
EVENTS_FOLDER = (".local", "state", "claude-manager")
EVENTS_NAME = "monitor-events.jsonl"
FOLLOWER_NAME = "monitor-follower"
FOLLOWER_LOCK = "monitor-follower.lock"
RENEWAL_NAME = "renewal.json"
# Claude Desktop's account (`desktop/account_hook.py`); not monitoring's, so `clear` leaves it.
DESKTOP_ACCOUNT_NAME = "desktop-account.json"
MAX_RENEWAL = 64 << 10
MAX_ROOT_FILE = 1 << 20
MAX_REQUEST = 1 << 20
MAX_CLAUDE_JSON = 32 << 20
MAX_LINE = 2048
CHUNK = 1 << 16
EMPTY_AT = 64 << 10
POLL_SECONDS = 0.25
KEEPALIVE_SECONDS = 5
RUN_SECONDS = 50 * 60
TAKEOVER_SECONDS = 10
# The marketplace folder as `bridge.py` writes it (docs/organizations.md).
MARKETPLACE_LOCK = ".lock"
MARKETPLACE_STAGING = ".marketplace."
MAX_MARKETPLACE_ENTRIES = 256
# The bridge's script runs for 25 seconds at most; the install is given 30 in all.
MARKETPLACE_LOCK_SECONDS = 15


class Refused(Exception):
    pass


def answer(**fields):
    sys.stdout.write(json.dumps(fields, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def home():
    import pwd

    return pwd.getpwuid(os.getuid()).pw_dir


def read_limited(descriptor, limit):
    data = bytearray()
    while len(data) <= limit:
        chunk = os.read(descriptor, CHUNK)
        if not chunk:
            return bytes(data)
        data += chunk
    return None


def folders_are_safe(path):
    """Every folder above `path` is a real folder of root's; ours are writable by root only."""
    folder = os.path.dirname(path)
    while True:
        info = os.lstat(folder)
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != 0:
            return False
        if folder in OWN_FOLDERS and info.st_mode & 0o022:
            return False
        if folder == "/":
            return True
        folder = os.path.dirname(folder)


def state_of(path):
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        return {"state": "missing"}
    if (
        not stat.S_ISREG(info.st_mode)
        or info.st_uid != 0
        or info.st_mode & 0o022
        or not folders_are_safe(path)
    ):
        return {"state": "unsafe"}
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        data = read_limited(descriptor, MAX_ROOT_FILE)
    finally:
        os.close(descriptor)
    if data is None:
        return {"state": "unsafe"}
    return {"state": "present", "sha256": hashlib.sha256(data).hexdigest()}


def account():
    """Who Claude Code is signed in as, from ~/.claude.json; "unknown" if it can't be read."""
    path = os.path.join(home(), ".claude.json")
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    except FileNotFoundError:
        return {"state": "signedOut"}
    except OSError:
        return {"state": "unknown"}
    try:
        data = read_limited(descriptor, MAX_CLAUDE_JSON)
    finally:
        os.close(descriptor)
    try:
        document = json.loads(data.decode("utf-8")) if data is not None else None
    except ValueError:
        document = None
    if not isinstance(document, dict):
        return {"state": "unknown"}
    signed_in = document.get("oauthAccount")
    email = signed_in.get("emailAddress") if isinstance(signed_in, dict) else None
    if isinstance(email, str) and email:
        return {"state": "signedIn", "email": email}
    return {"state": "signedOut"}


def marketplace_digest():
    """The marketplace folder's digest as an install leaves it beside the folder, read from what
    the folder holds; None unless it is just what an install leaves. Never fails the status."""
    try:
        entries = read_entries(MARKETPLACE, OWNER[0])
    except Exception:
        return None
    return None if entries is None else entries_digest(entries)


def desktop_account():
    """The account Claude Desktop recorded and what Claude Code itself signs in with, as the
    daemon's reader of the sign-in tells them; empty without a record."""
    folder = home()
    email = desktop_email(os.path.join(folder, *EVENTS_FOLDER, DESKTOP_ACCOUNT_NAME))
    if email is None:
        return {}
    credentials = os.path.join(folder, ".claude", ".credentials.json")
    claude = os.path.join(folder, ".local", "bin", "claude")
    login = cli_login(credentials, claude, os.path.join(folder, ".claude.json"), os.environ)
    found = {"desktopEmail": email}
    return found if login is None else {**found, "cliLogin": login}


def status():
    answer(
        hook=state_of(HOOK),
        settings=state_of(SETTINGS),
        marketplace=marketplace_digest(),
        account=account(),
        **desktop_account(),
    )


def ensure_folder(path):
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        os.makedirs(path, 0o755)
        info = os.lstat(path)
    if stat.S_ISLNK(info.st_mode):
        os.unlink(path)
        os.mkdir(path, 0o755)
        info = os.lstat(path)
    if not stat.S_ISDIR(info.st_mode):
        raise Refused("folder")
    if (info.st_uid, info.st_gid) != OWNER:
        os.lchown(path, *OWNER)
    if stat.S_IMODE(info.st_mode) != 0o755:
        os.chmod(path, 0o755)


def write_root_file(path, data, mode):
    folder, name = os.path.split(path)
    temporary = os.path.join(folder, ".%s.%s.tmp" % (name, secrets.token_hex(8)))
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(temporary, flags, 0o600)
    try:
        view = memoryview(data)
        while view:
            view = view[os.write(descriptor, view) :]
        os.fchown(descriptor, *OWNER)
        os.fchmod(descriptor, mode)
        os.fsync(descriptor)
    finally:
        os.close(descriptor)
    try:
        os.rename(temporary, path)
    except OSError:
        os.unlink(temporary)
        raise


def marketplace_tree(files):
    """The marketplace folder's files from the request, as {path: bytes}; Refused unless every
    path is a plain relative one."""
    if not isinstance(files, dict) or not files or len(files) > MAX_MARKETPLACE_ENTRIES:
        raise Refused("marketplace")
    tree = {}
    for path, content in files.items():
        parts = path.split("/") if isinstance(path, str) else []
        if (
            not parts
            or any(part in ("", ".", "..") or "\0" in part for part in parts)
            or not isinstance(content, str)
        ):
            raise Refused("marketplace")
        tree[path] = content.encode("utf-8")
    if len(tree_entries(tree)) > MAX_MARKETPLACE_ENTRIES:
        raise Refused("marketplace")
    return tree


def tree_entries(tree):
    """Every folder (None) and file (the SHA-256 of what it holds) of a tree, by path, exactly
    as `bridge.py` lists them."""
    entries = {}
    for path, content in tree.items():
        parts = path.split("/")
        for depth in range(1, len(parts)):
            entries["/".join(parts[:depth]) + "/"] = None
        entries[path] = hashlib.sha256(content).hexdigest()
    return entries


def entries_digest(entries):
    """The digest `bridge.py` leaves beside the folder; it must be made the same way."""
    listing = json.dumps(sorted(entries.items()), separators=(",", ":"))
    return hashlib.sha256(listing.encode()).hexdigest()


def read_entries(root, owner):
    """What a folder holds, as `tree_entries` tells it. None unless it is just what an install
    leaves: folders 0755 and files 0644, all `owner`'s, with no link or anything else among them."""
    into = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY | os.O_CLOEXEC
    found = {}
    left = [MAX_REQUEST]

    def expect(info, mode):
        if info.st_mode != mode or info.st_uid != owner:
            raise ValueError("not as installed")

    def read_folder(descriptor, prefix):
        try:
            expect(os.fstat(descriptor), stat.S_IFDIR | 0o755)
            with os.scandir(descriptor) as listing:
                listed = itertools.islice(listing, MAX_MARKETPLACE_ENTRIES + 1)
                names = [entry.name for entry in listed]
            for name in names:
                if len(found) >= MAX_MARKETPLACE_ENTRIES:
                    raise ValueError("too many entries")
                info = os.stat(name, dir_fd=descriptor, follow_symlinks=False)
                if stat.S_ISDIR(info.st_mode):
                    found[prefix + name + "/"] = None
                    read_folder(os.open(name, into, dir_fd=descriptor), prefix + name + "/")
                    continue
                flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
                plain = os.open(name, flags, dir_fd=descriptor)
                try:
                    expect(os.fstat(plain), stat.S_IFREG | 0o644)
                    content = read_limited(plain, left[0])
                finally:
                    os.close(plain)
                if content is None:
                    raise ValueError("too large")
                left[0] -= len(content)
                found[prefix + name] = hashlib.sha256(content).hexdigest()
        finally:
            os.close(descriptor)

    try:
        read_folder(os.open(root, into), "")
    except (OSError, ValueError):
        return None
    return found


def read_stamp(path):
    """The digest the last install left beside the folder: None without one, "" when unreadable."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except FileNotFoundError:
        return None
    except OSError:
        return ""
    try:
        if not stat.S_ISREG(os.fstat(descriptor).st_mode):
            return ""
        return os.read(descriptor, 128).decode("ascii", "replace").strip()
    except OSError:
        return ""
    finally:
        os.close(descriptor)


def remove_any(path):
    """Removes whatever is at `path`, a link itself and never what it points to."""
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        return
    if stat.S_ISDIR(info.st_mode):
        shutil.rmtree(path)
    else:
        os.unlink(path)


def lock_marketplace(parent, seconds):
    """The lock `bridge.py`'s root script also takes, so neither removes the other's staging
    folder. Answers its descriptor, or None when it stays held."""
    path = os.path.join(parent, MARKETPLACE_LOCK)
    try:
        if not stat.S_ISREG(os.lstat(path).st_mode):
            remove_any(path)
    except FileNotFoundError:
        pass
    flags = os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
    descriptor = os.open(path, flags, 0o644)
    try:
        if stat.S_ISREG(os.fstat(descriptor).st_mode) and wait_for_lock(descriptor, seconds):
            return descriptor
    except BaseException:
        os.close(descriptor)
        raise
    os.close(descriptor)
    return None


def write_tree(folder, tree):
    """Writes `tree` into a new `folder` as an install leaves it."""
    os.mkdir(folder, 0o700)
    folders = {folder}
    for path, content in tree.items():
        parts = path.split("/")
        place = folder
        for part in parts[:-1]:
            place = os.path.join(place, part)
            if place not in folders:
                os.mkdir(place, 0o700)
                folders.add(place)
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
        descriptor = os.open(os.path.join(place, parts[-1]), flags, 0o600)
        try:
            view = memoryview(content)
            while view:
                view = view[os.write(descriptor, view) :]
            os.fchown(descriptor, *OWNER)
            os.fchmod(descriptor, 0o644)
        finally:
            os.close(descriptor)
    for place in folders:
        os.lchown(place, *OWNER)
        os.chmod(place, 0o755)


def replace_marketplace(tree, target, digest):
    """With the lock held: swaps in a fresh copy with two renames, so a session starting in
    between finds no plugin there, never half of one, then leaves the digest beside it."""
    parent = os.path.dirname(target)
    for name in os.listdir(parent):
        if name.startswith(MARKETPLACE_STAGING):
            remove_any(os.path.join(parent, name))
    hold = tempfile.mkdtemp(prefix=MARKETPLACE_STAGING, dir=parent)
    try:
        write_tree(os.path.join(hold, "new"), tree)
        old = os.path.join(hold, "old")
        if os.path.lexists(target):
            os.rename(target, old)
        try:
            os.rename(os.path.join(hold, "new"), target)
        except OSError:
            if os.path.lexists(old):
                os.rename(old, target)
            raise
        stamp = os.path.join(hold, "digest")
        write_root_file(stamp, (digest + "\n").encode("ascii"), 0o644)
        if os.path.isdir(target + ".digest") and not os.path.islink(target + ".digest"):
            shutil.rmtree(target + ".digest")
        os.rename(stamp, target + ".digest")
    finally:
        shutil.rmtree(hold, ignore_errors=True)


def install_marketplace(tree, target):
    """Makes `target` hold `tree`, and answers what `bridge.py` would call it: installed,
    current, repaired (changed since the last install) or unavailable. Never raises."""
    try:
        wanted = tree_entries(tree)
        if read_entries(target, OWNER[0]) == wanted:
            return "current"
        parent = os.path.dirname(target)
        if os.path.islink(parent):
            return "unavailable"
        ensure_folder(parent)
        lock = lock_marketplace(parent, MARKETPLACE_LOCK_SECONDS)
        if lock is None:
            return "unavailable"
        try:
            found = read_entries(target, OWNER[0])
            if found == wanted:
                return "current"
            stamp = read_stamp(target + ".digest")
            replace_marketplace(tree, target, entries_digest(wanted))
            if read_entries(target, OWNER[0]) != wanted:
                return "unavailable"
        finally:
            os.close(lock)
        is_untouched = stamp is None or (found is not None and stamp == entries_digest(found))
        return "installed" if is_untouched else "repaired"
    except Exception:
        return "unavailable"


def install_files(request):
    """Answers the marketplace folder's state; raises for anything else that goes wrong."""
    if not isinstance(request, dict):
        raise Refused("request")
    hook, settings = request.get("hook"), request.get("settings")
    if not isinstance(hook, str) or not isinstance(settings, str):
        raise Refused("request")
    json.loads(settings)
    tree = marketplace_tree(request.get("marketplace"))
    for folder in OWN_FOLDERS:
        ensure_folder(folder)
    # The folder before the settings that enable it, the marker before `cm` looks for it.
    marketplace = install_marketplace(tree, MARKETPLACE)
    write_root_file(MARKER, MARKER_CONTENT, 0o644)
    write_root_file(HOOK, hook.encode("utf-8"), 0o755)
    write_root_file(SETTINGS, settings.encode("utf-8"), 0o644)
    return marketplace


def install():
    raw = sys.stdin.buffer.read(MAX_REQUEST + 1)
    if len(raw) > MAX_REQUEST:
        raise Refused("size")
    marketplace = install_files(json.loads(raw.decode("utf-8")))
    answer(state="installed", marketplace=marketplace)


def remove():
    for path in (SETTINGS, MARKER, HOOK):
        try:
            info = os.lstat(path)
        except FileNotFoundError:
            continue
        if not stat.S_ISDIR(info.st_mode):
            os.unlink(path)
    for folder in EMPTIED_FOLDERS:
        try:
            os.rmdir(folder)
        except OSError:
            pass
    answer(state="removed")


def events_folder():
    return os.path.join(home(), *EVENTS_FOLDER)


def unlink_quietly(path):
    try:
        os.unlink(path)
    except FileNotFoundError:
        pass


def wait_for_lock(descriptor, seconds):
    import fcntl

    deadline = time.monotonic() + seconds
    while True:
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return True
        except OSError:
            if time.monotonic() >= deadline:
                return False
            time.sleep(POLL_SECONDS / 5)


class Claim:
    """The right to read the event file, which one follower holds at a time."""

    def __init__(self, folder):
        self.folder = folder
        self.token = secrets.token_hex(16).encode()
        self.descriptor = None

    def take(self, seconds):
        """Names this follower, then waits for the one before to notice and let go."""
        os.makedirs(self.folder, 0o700, exist_ok=True)
        name = os.path.join(self.folder, FOLLOWER_NAME)
        temporary = "%s.%s.tmp" % (name, secrets.token_hex(8))
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
        descriptor = os.open(temporary, flags, 0o600)
        try:
            os.write(descriptor, self.token)
        finally:
            os.close(descriptor)
        os.rename(temporary, name)
        flags = os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC
        self.descriptor = os.open(os.path.join(self.folder, FOLLOWER_LOCK), flags, 0o600)
        return wait_for_lock(self.descriptor, seconds)

    def is_held(self):
        """Whether no other follower (or `clear`) came along since."""
        path = os.path.join(self.folder, FOLLOWER_NAME)
        try:
            descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        except OSError:
            return False
        try:
            return os.read(descriptor, 64) == self.token
        finally:
            os.close(descriptor)

    def release(self):
        if self.descriptor is not None:
            os.close(self.descriptor)
            self.descriptor = None


def clear_folder(folder):
    """Stops the follower, then deletes the event file and the follower's files."""
    unlink_quietly(os.path.join(folder, FOLLOWER_NAME))
    lock = os.path.join(folder, FOLLOWER_LOCK)
    try:
        descriptor = os.open(lock, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
    except OSError:
        descriptor = None
    if descriptor is not None:
        try:
            wait_for_lock(descriptor, TAKEOVER_SECONDS)
        finally:
            os.close(descriptor)
    for name in (EVENTS_NAME, FOLLOWER_LOCK, RENEWAL_NAME):
        unlink_quietly(os.path.join(folder, name))
    try:
        os.rmdir(folder)
    except OSError:
        pass


def clear():
    clear_folder(events_folder())
    answer(state="cleared")


def write_private(path, data):
    """Replaces `path` with `data`, readable by the user alone, never through a link."""
    temporary = "%s.%s.tmp" % (path, secrets.token_hex(8))
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(temporary, flags, 0o600)
    try:
        view = memoryview(data)
        while view:
            view = view[os.write(descriptor, view):]
        os.fsync(descriptor)
    except BaseException:
        os.close(descriptor)
        unlink_quietly(temporary)
        raise
    os.close(descriptor)
    os.rename(temporary, path)


def renewal():
    data = sys.stdin.buffer.read(MAX_RENEWAL + 1)
    if len(data) > MAX_RENEWAL:
        raise Refused("size")
    folder = events_folder()
    path = os.path.join(folder, RENEWAL_NAME)
    if not data.strip():
        unlink_quietly(path)
        answer(state="removed")
        return
    if not isinstance(json.loads(data), dict):
        raise Refused("renewal")
    os.makedirs(folder, 0o700, exist_ok=True)
    write_private(path, data)
    answer(state="written")


class Follower:
    def __init__(self, path, inode, offset, output, claim=None):
        self.path = path
        self.inode = inode
        self.offset = offset
        self.output = output
        self.claim = claim
        self.checked = time.monotonic()
        self.descriptor = None
        self.pending = b""
        self.is_skipping = False
        self.last_output = time.monotonic()

    def emit(self, data):
        self.output.write(data + b"\n")
        self.output.flush()
        self.last_output = time.monotonic()

    def moved(self, inode, offset):
        self.inode, self.offset = inode, offset
        self.pending, self.is_skipping = b"", False
        self.emit(b"P %d %d" % (inode, offset))

    def close(self):
        if self.descriptor is not None:
            os.close(self.descriptor)
            self.descriptor = None

    def open(self):
        try:
            descriptor = os.open(self.path, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
        except OSError:
            return False
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode):
            os.close(descriptor)
            return False
        self.descriptor = descriptor
        self.pending, self.is_skipping = b"", False
        if info.st_ino != self.inode or info.st_size < self.offset:
            self.moved(info.st_ino, 0)
        os.lseek(descriptor, self.offset, os.SEEK_SET)
        return True

    def take(self, chunk):
        lines = (self.pending + chunk).split(b"\n")
        self.pending = lines.pop()
        for line in lines:
            self.offset += len(line) + 1
            if self.is_skipping:
                self.is_skipping = False
            elif len(line) <= MAX_LINE:
                self.emit(b"L %d %d " % (self.inode, self.offset) + line)
        if len(self.pending) > MAX_LINE:
            self.offset += len(self.pending)
            self.pending, self.is_skipping = b"", True

    def is_replaced(self):
        try:
            return os.lstat(self.path).st_ino != self.inode
        except OSError:
            return True

    def settle(self):
        """At the end of the file: notice truncation and replacement, and empty a read file."""
        if self.is_replaced():
            self.close()
            return
        size = os.fstat(self.descriptor).st_size
        if size < self.offset + len(self.pending):
            os.lseek(self.descriptor, 0, os.SEEK_SET)
            self.moved(self.inode, 0)
        elif (
            not self.pending
            and not self.is_skipping
            and self.offset >= EMPTY_AT
            and self.is_current()
        ):
            import fcntl

            fcntl.flock(self.descriptor, fcntl.LOCK_EX)
            try:
                if os.fstat(self.descriptor).st_size == self.offset:
                    os.ftruncate(self.descriptor, 0)
                    os.lseek(self.descriptor, 0, os.SEEK_SET)
                    self.moved(self.inode, 0)
            finally:
                fcntl.flock(self.descriptor, fcntl.LOCK_UN)

    def step(self):
        """Reads what there is; whether more may follow at once."""
        if self.descriptor is None and not self.open():
            return False
        chunk = os.read(self.descriptor, CHUNK)
        if chunk:
            self.take(chunk)
            return True
        self.settle()
        return False

    def is_current(self):
        return self.claim is None or self.claim.is_held()

    def is_superseded(self):
        """Checked every poll: another follower took over, so this one stops reading."""
        now = time.monotonic()
        if now - self.checked < POLL_SECONDS:
            return False
        self.checked = now
        return not self.is_current()

    def run(self, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if self.is_superseded():
                return
            if not self.step():
                if time.monotonic() - self.last_output >= KEEPALIVE_SECONDS:
                    self.emit(b"K")
                time.sleep(POLL_SECONDS)


def follow(inode, offset):
    if inode < 0 or offset < 0:
        raise Refused("position")
    folder = events_folder()
    claim = Claim(folder)
    if not claim.take(TAKEOVER_SECONDS):
        raise Refused("another follower")
    path = os.path.join(folder, EVENTS_NAME)
    try:
        Follower(path, inode, offset, sys.stdout.buffer, claim).run(RUN_SECONDS)
    finally:
        claim.release()


def main(arguments):
    operation = arguments[0] if arguments else ""
    try:
        if operation == "status":
            status()
        elif operation == "install":
            install()
        elif operation == "remove":
            remove()
        elif operation == "clear":
            clear()
        elif operation == "renewal":
            renewal()
        elif operation == "follow":
            follow(int(arguments[1]), int(arguments[2]))
        else:
            raise Refused("operation")
    except BrokenPipeError:
        return 0
    except Refused as refusal:
        sys.stderr.write("refused: %s\n" % refusal)
        return 3
    except Exception as error:
        sys.stderr.write("%s: %s\n" % (type(error).__name__, error))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
