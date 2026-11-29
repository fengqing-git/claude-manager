"""Receiver plugins inside Linux: vendor packages, unpacked and run as root.

Each plugin has a folder of root's, `/var/lib/cm/plugins/<id>/`: `files/` is the unpacked
package and `state.json` records how its last install went. Every operation runs as root and
answers one JSON line on stdout:

  status                               every plugin's state.json, as one array
  install <id> <name> <sha256> <user>  reads the zip on stdin and checks it, unpacks it into
                                       <id>/.new-<sha256>/ and runs `sh install.sh` there; that
                                       folder becomes <id>/files/ on success, and on a failure
                                       when files/ holds no package that installed
  remove <id> <user>                   runs files/uninstall.sh if there is one, then deletes
                                       <id>/ whatever it did, never into another mount

A refusal (bad arguments, a zip that breaks a rule) exits 3 with "refused: <why>" on stderr
and writes nothing. Paths come only from BASE and the checked id and names; links are never
followed: folders are walked by descriptor with O_NOFOLLOW, and files are created under them
with O_EXCL. Scripts run with umask 022 in a session of their own, and what is left of the
group is ended when they exit or run out of time. See docs/receiver-plugins.md.
"""

import hashlib
import json
import os
import re
import secrets
import select
import signal
import stat
import subprocess
import sys
import time
import zipfile

BASE = "/var/lib/cm/plugins"
# Who owns what the helper writes; tests set None to leave ownership as it is.
OWNER = (0, 0)
MAX_ZIP = 16 << 20
MAX_ENTRIES = 1000
MAX_UNPACKED = 64 << 20
MAX_SEGMENT = 255
MAX_STATE = 64 << 10
MAX_LISTED = 64
OUTPUT_TAIL = 4096
INSTALL_SECONDS = 300
UNINSTALL_SECONDS = 120
LOCK_SECONDS = 10
GRACE_SECONDS = 2
POLL_SECONDS = 0.1
CHUNK = 1 << 16
DRAIN_CHUNKS = 64
SHELL = "/bin/sh"
SCRIPT_UMASK = 0o022
PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
STATES = ("installed", "failed")
# The top folder Finder's Compress and ditto put AppleDouble files in.
MAC_METADATA = "__MACOSX"
# Where Linux tells which mount an open file is on; deleting there refuses to go on without.
FDINFO = "/proc/self/fdinfo"
NEEDS_MOUNT_IDS = sys.platform.startswith("linux")
MAX_FDINFO = 4096

ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
NAME = re.compile(r"[a-z0-9][a-z0-9._-]{0,63}")
SHA256 = re.compile(r"[0-9a-f]{64}")
USER = re.compile(r"[a-z_][a-z0-9_-]{0,31}")

FOLDER = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC
NEW_FILE = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC


class Refused(Exception):
    pass


def checked(pattern, value, what):
    if not isinstance(value, str) or not pattern.fullmatch(value):
        raise Refused(what)
    return value


def owner_uid():
    return OWNER[0] if OWNER is not None else os.geteuid()


def own(descriptor, mode):
    if OWNER is not None:
        os.fchown(descriptor, *OWNER)
    os.fchmod(descriptor, mode)


def is_ours(info):
    """Belongs to root and only root can change it."""
    return info.st_uid == owner_uid() and not info.st_mode & 0o022


def write_all(descriptor, data):
    view = memoryview(data)
    while view:
        view = view[os.write(descriptor, view) :]


def read_limited(descriptor, limit):
    data = bytearray()
    while len(data) <= limit:
        chunk = os.read(descriptor, CHUNK)
        if not chunk:
            return bytes(data)
        data += chunk
    return None


# Folders


def open_folder(parent, name, mode=None):
    """`name` in the folder `parent` (a descriptor), never through a link; made root's with
    `mode` when it is missing and `mode` is given."""
    try:
        return os.open(name, FOLDER, dir_fd=parent)
    except FileNotFoundError:
        if mode is None:
            raise
    os.mkdir(name, 0o700, dir_fd=parent)
    descriptor = os.open(name, FOLDER, dir_fd=parent)
    own(descriptor, mode)
    return descriptor


def open_base(create):
    """BASE as a descriptor, reached from / without following links; None when it is missing
    and `create` is false. Refuses a BASE (or, as root, a folder above it) others can change;
    an install makes BASE 0700."""
    parts = [part for part in BASE.split("/") if part]
    descriptor = os.open("/", FOLDER)
    try:
        for index, part in enumerate(parts):
            is_last = index == len(parts) - 1
            mode = (0o700 if is_last else 0o755) if create else None
            try:
                child = open_folder(descriptor, part, mode)
            except FileNotFoundError:
                return None
            except OSError:
                raise Refused("unsafe folder")
            os.close(descriptor)
            descriptor = child
            info = os.fstat(descriptor)
            if (is_last or OWNER is not None) and not is_ours(info):
                raise Refused("unsafe folder")
            if is_last and create and info.st_mode & 0o077:
                os.fchmod(descriptor, 0o700)
        result, descriptor = descriptor, None
        return result
    finally:
        if descriptor is not None:
            os.close(descriptor)


def open_plugin(base, plugin_id, create):
    """The plugin's folder in BASE; None when it is missing and `create` is false."""
    try:
        descriptor = open_folder(base, plugin_id, 0o700 if create else None)
    except FileNotFoundError:
        return None
    except OSError:
        raise Refused("unsafe folder")
    if not is_ours(os.fstat(descriptor)):
        os.close(descriptor)
        raise Refused("unsafe folder")
    return descriptor


def mount_of(descriptor):
    """The id of the mount the open file is on, as Linux tells in fdinfo; None where it does
    not, which on Linux is refused."""
    try:
        source = os.open("%s/%d" % (FDINFO, descriptor), os.O_RDONLY | os.O_CLOEXEC)
    except OSError:
        source = None
    if source is not None:
        try:
            data = read_limited(source, MAX_FDINFO) or b""
        finally:
            os.close(source)
        for line in data.splitlines():
            key, _, value = line.partition(b":")
            if key == b"mnt_id" and value.strip().isdigit():
                return int(value)
    if NEEDS_MOUNT_IDS:
        raise Refused("mount unknown")
    return None


def place_of(descriptor):
    """The file system and mount the open folder is on."""
    return os.fstat(descriptor).st_dev, mount_of(descriptor)


def open_within(parent, name, place):
    """The folder `name` in `parent`, refused when it is on another file system or mount
    than `place`, as a bind mount would be."""
    descriptor = os.open(name, FOLDER, dir_fd=parent)
    try:
        if place_of(descriptor) != place:
            raise Refused("another mount inside")
    except BaseException:
        os.close(descriptor)
        raise
    return descriptor


def remove_tree(parent, name, place=None):
    """Deletes `name` in the folder `parent` and everything in it, without following links
    or leaving the mount `place` (by default the one `parent` is on)."""
    try:
        top = os.stat(name, dir_fd=parent, follow_symlinks=False)
    except FileNotFoundError:
        return
    if not stat.S_ISDIR(top.st_mode):
        os.unlink(name, dir_fd=parent)
        return
    if place is None:
        place = place_of(parent)
    levels = [(parent, name, open_within(parent, name, place))]
    try:
        while levels:
            holder, current, descriptor = levels[-1]
            deeper = None
            with os.scandir(descriptor) as entries:
                for entry in entries:
                    if stat.S_ISDIR(entry.stat(follow_symlinks=False).st_mode):
                        deeper = entry.name
                        break
                    os.unlink(entry.name, dir_fd=descriptor)
            if deeper is None:
                levels.pop()
                os.close(descriptor)
                os.rmdir(current, dir_fd=holder)
            else:
                levels.append((descriptor, deeper, open_within(descriptor, deeper, place)))
    finally:
        for _, _, descriptor in levels:
            os.close(descriptor)


def has_folder(parent, name):
    try:
        return stat.S_ISDIR(os.stat(name, dir_fd=parent, follow_symlinks=False).st_mode)
    except FileNotFoundError:
        return False


def lock(base):
    """Holds BASE/.lock, so one install or removal runs at a time."""
    import fcntl

    flags = os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(".lock", flags, 0o600, dir_fd=base)
    deadline = time.monotonic() + LOCK_SECONDS
    while True:
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return descriptor
        except BlockingIOError:
            if time.monotonic() >= deadline:
                os.close(descriptor)
                raise Refused("busy")
            time.sleep(POLL_SECONDS)


# The package


class Entry:
    def __init__(self, info, parts, is_folder, mode):
        self.info = info
        self.parts = parts
        self.is_folder = is_folder
        self.mode = mode


class Node:
    """A path in the package: a folder (named, or implied by what is in it) or a file."""

    def __init__(self):
        self.children = {}
        self.kind = None


def name_of(info):
    """The entry's name as UTF-8, exactly as the archive has it."""
    name = info.orig_filename
    if info.filename != name:
        raise Refused("ambiguous name")
    if not info.flag_bits & 0x800:
        try:
            name = name.encode("cp437").decode("utf-8")
        except UnicodeError:
            raise Refused("name is not UTF-8")
    return name


def parts_of(name):
    if not name or name.startswith("/") or "\\" in name or "\0" in name:
        raise Refused("path")
    segments = name.split("/")
    if ".." in segments:
        raise Refused("path")
    parts = [segment for segment in segments if segment not in ("", ".")]
    if not parts or any(len(part.encode("utf-8")) > MAX_SEGMENT for part in parts):
        raise Refused("path")
    return parts


def kind_of(info, name):
    """Whether the entry is a folder; links and other special files are refused."""
    kind = stat.S_IFMT(info.external_attr >> 16)
    is_folder = name.endswith("/")
    if kind == stat.S_IFLNK:
        raise Refused("link")
    if kind not in (0, stat.S_IFREG, stat.S_IFDIR):
        raise Refused("special file")
    if kind and (kind == stat.S_IFDIR) != is_folder:
        raise Refused("ambiguous entry")
    if is_folder and info.file_size:
        raise Refused("ambiguous entry")
    return is_folder


def place(root, parts, is_folder):
    """Adds the path to the tree, refusing a second entry for it or a file in the way."""
    node = root
    for part in parts[:-1]:
        node = node.children.setdefault(part, Node())
        if node.kind == "file":
            raise Refused("path conflict")
    last = node.children.get(parts[-1])
    if last is None:
        last = node.children[parts[-1]] = Node()
    elif last.kind is not None:
        raise Refused("duplicate")
    elif not is_folder:
        raise Refused("path conflict")
    last.kind = "folder" if is_folder else "file"


def is_file(node, name):
    child = node.children.get(name)
    return child is not None and child.kind == "file"


def open_package(data):
    """The zip in `data` and the entries to unpack, every rule checked and every file read
    through, so nothing is written for a package that would be refused. Entries under
    `__MACOSX/` keep every rule but are never unpacked, and they are no top folder."""
    import io

    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
        infos = archive.infolist()
    except Exception:
        raise Refused("not a zip")
    if len(infos) > MAX_ENTRIES:
        raise Refused("too many entries")
    root = Node()
    entries = []
    declared = 0
    for info in infos:
        name = name_of(info)
        parts = parts_of(name)
        is_folder = kind_of(info, name)
        if info.flag_bits & 0x1:
            raise Refused("encrypted")
        place(root, parts, is_folder)
        declared += info.file_size
        if declared > MAX_UNPACKED:
            raise Refused("too large")
        mode = 0o755 if is_folder or (info.external_attr >> 16) & 0o111 else 0o644
        entries.append(Entry(info, parts, is_folder, mode))
    tops = [node for name, node in root.children.items() if name != MAC_METADATA]
    if is_file(root, "install.sh"):
        strip = 0
    elif len(tops) == 1:
        (top,) = tops
        if top.kind == "file" or not is_file(top, "install.sh"):
            raise Refused("no install.sh")
        strip = 1
    else:
        raise Refused("no install.sh")
    unpacked = 0
    for entry in entries:
        if not entry.is_folder:
            unpacked += read_through(archive, entry.info, unpacked, None)
    kept = []
    for entry in entries:
        if entry.parts[0] == MAC_METADATA:
            continue
        entry.parts = entry.parts[strip:]
        if entry.parts:
            kept.append(entry)
    return archive, kept


def read_through(archive, info, unpacked, descriptor):
    """Reads the entry (writing it to `descriptor` if given); the bytes it holds."""
    count = 0
    try:
        with archive.open(info) as source:
            while True:
                chunk = source.read(CHUNK)
                if not chunk:
                    break
                count += len(chunk)
                if count > info.file_size or unpacked + count > MAX_UNPACKED:
                    raise Refused("too large")
                if descriptor is not None:
                    write_all(descriptor, chunk)
    except Refused:
        raise
    except Exception as error:
        if descriptor is not None and isinstance(error, OSError):
            raise
        raise Refused("corrupt or unsupported entry")
    if count != info.file_size:
        raise Refused("corrupt entry")
    return count


def unpack(archive, entries, folder):
    """Writes `entries` in the folder `folder`: folders 0755, files 0644 or 0755, root's."""
    unpacked = 0
    for entry in entries:
        # Checked already; a folder descriptor would follow "..", so once more here.
        if any(part in ("", ".", "..") or "/" in part or "\0" in part for part in entry.parts):
            raise Refused("path")
        parent = os.dup(folder)
        try:
            for part in entry.parts[:-1]:
                child = open_folder(parent, part, 0o755)
                os.close(parent)
                parent = child
            last = entry.parts[-1]
            if entry.is_folder:
                os.close(open_folder(parent, last, 0o755))
                continue
            descriptor = os.open(last, NEW_FILE, 0o600, dir_fd=parent)
            try:
                unpacked += read_through(archive, entry.info, unpacked, descriptor)
                own(descriptor, entry.mode)
            finally:
                os.close(descriptor)
        finally:
            os.close(parent)


# Scripts


def environment(plugin_id, name, sha256, user):
    return {
        "PATH": PATH,
        "HOME": "/root",
        "LANG": "C.UTF-8",
        "CM_PLUGIN_ID": plugin_id,
        "CM_PLUGIN_NAME": name,
        "CM_PLUGIN_SHA256": sha256,
        "CM_ACCOUNT_USER": user,
    }


def signal_group(process, number):
    """Whether the script's process group was there to signal. Its id stays the script's
    while anything is in the group, even after the script itself is reaped."""
    try:
        os.killpg(process.pid, number)
        return True
    except (ProcessLookupError, PermissionError):
        return False


def end_group(process):
    """Ends what is left of the script's process group, the script too if it still runs:
    politely, then for good once the grace is over."""
    if signal_group(process, signal.SIGTERM):
        deadline = time.monotonic() + GRACE_SECONDS
        while time.monotonic() < deadline:
            process.poll()
            if not signal_group(process, 0):
                break
            time.sleep(POLL_SECONDS)
        signal_group(process, signal.SIGKILL)
    process.wait()


def keep_tail(tail, chunk):
    tail += chunk
    if len(tail) > OUTPUT_TAIL:
        del tail[: len(tail) - OUTPUT_TAIL]


def drain(descriptor, tail):
    """What the pipe holds right now, up to a bound so a script that never stops writing
    still runs out of time; whether it is still open."""
    for _ in range(DRAIN_CHUNKS):
        try:
            chunk = os.read(descriptor, CHUNK)
        except BlockingIOError:
            return True
        if not chunk:
            return False
        keep_tail(tail, chunk)
    return True


def run_script(script, folder, env, seconds):
    """Runs `sh <script>` in the folder `folder` (a descriptor) with `env`, umask 022 and
    stdin from /dev/null, in a session of its own, and ends what is left of that session's
    process group once it exits; its exit code (None if a signal ended it), the end of its
    output, and whether it ran out of time."""
    os.fchdir(folder)
    try:
        process = subprocess.Popen(
            ["sh", script],
            executable=SHELL,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            close_fds=True,
            start_new_session=True,
            umask=SCRIPT_UMASK,
        )
    finally:
        os.chdir("/")
    descriptor = process.stdout.fileno()
    os.set_blocking(descriptor, False)
    tail = bytearray()
    is_open = True
    is_late = False
    deadline = time.monotonic() + seconds
    try:
        while process.poll() is None:
            left = deadline - time.monotonic()
            if left <= 0:
                is_late = True
                end_group(process)
                break
            if is_open:
                ready, _, _ = select.select([descriptor], [], [], min(left, POLL_SECONDS))
                if ready:
                    is_open = drain(descriptor, tail)
            else:
                try:
                    process.wait(timeout=min(left, POLL_SECONDS))
                except subprocess.TimeoutExpired:
                    pass
        if is_open:
            drain(descriptor, tail)
    finally:
        process.stdout.close()
        if not is_late:
            end_group(process)
    code = process.returncode
    if is_late:
        note = "\n[%s did not finish within %d seconds and was stopped]\n" % (script, seconds)
        return None, text_of(tail, note), True
    if code < 0:
        note = "\n[%s was ended by signal %d]\n" % (script, -code)
        return None, text_of(tail, note), False
    return code, text_of(tail), False


def text_of(tail, note=""):
    """The last OUTPUT_TAIL bytes as text, without control characters other than line breaks
    and tabs."""
    data = (bytes(tail) + note.encode("utf-8"))[-OUTPUT_TAIL:]
    text = data.decode("utf-8", "replace").lstrip("�").replace("\r\n", "\n")
    return "".join(
        character
        for character in text
        if character in "\n\t" or not (character < " " or "\x7f" <= character <= "\x9f")
    )


# State


def at():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def write_state(folder, record):
    data = (json.dumps(record, separators=(",", ":"), sort_keys=True) + "\n").encode("utf-8")
    temporary = ".state.%s.tmp" % secrets.token_hex(8)
    descriptor = os.open(temporary, NEW_FILE, 0o600, dir_fd=folder)
    try:
        write_all(descriptor, data)
        own(descriptor, 0o600)
        os.fsync(descriptor)
    finally:
        os.close(descriptor)
    try:
        os.rename(temporary, "state.json", src_dir_fd=folder, dst_dir_fd=folder)
    except OSError:
        os.unlink(temporary, dir_fd=folder)
        raise


def read_state(folder, plugin_id):
    """The plugin's state.json if it is ours and well formed, else None."""
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
    try:
        descriptor = os.open("state.json", flags, dir_fd=folder)
    except OSError:
        return None
    try:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode) or not is_ours(info) or info.st_size > MAX_STATE:
            return None
        data = read_limited(descriptor, MAX_STATE)
    finally:
        os.close(descriptor)
    try:
        record = json.loads(data.decode("utf-8")) if data is not None else None
    except ValueError:
        return None
    return record if is_record(record, plugin_id) else None


def is_text(value, limit):
    if not isinstance(value, str) or len(value) > limit:
        return False
    try:
        value.encode("utf-8")
    except UnicodeError:
        return False
    return True


def matches(pattern, value):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def is_record(record, plugin_id):
    if not isinstance(record, dict):
        return False
    code = record.get("exitCode")
    kept = record.get("installedSha256")
    return (
        record.get("id") == plugin_id
        and matches(NAME, record.get("name"))
        and matches(SHA256, record.get("sha256"))
        and record.get("state") in STATES
        and (kept is None or matches(SHA256, kept))
        and (code is None or (type(code) is int and -(1 << 31) <= code < (1 << 31)))
        and is_text(record.get("at"), 64)
        and is_text(record.get("output"), OUTPUT_TAIL)
    )


def record_of(plugin_id, name, sha256, state, code, output, kept):
    """`sha256` is the package the last install was of; `kept`, the one in files/ whose
    install.sh succeeded, None when files/ holds none (a failed first install's own package,
    or nothing)."""
    return {
        "id": plugin_id,
        "name": name,
        "sha256": sha256,
        "state": state,
        "exitCode": code,
        "at": at(),
        "output": output,
        "installedSha256": kept,
    }


# Operations


def status():
    base = open_base(create=False)
    if base is None:
        return []
    try:
        with os.scandir(base) as entries:
            names = sorted(entry.name for entry in entries if ID.fullmatch(entry.name))
        records = []
        for plugin_id in names[:MAX_LISTED]:
            try:
                folder = open_plugin(base, plugin_id, create=False)
            except Refused:
                continue
            if folder is None:
                continue
            try:
                record = read_state(folder, plugin_id)
            finally:
                os.close(folder)
            if record is not None:
                records.append(record)
        return records
    finally:
        os.close(base)


def read_package(stream):
    data = stream.read(MAX_ZIP + 1)
    if len(data) > MAX_ZIP:
        raise Refused("package too large")
    return data


def check_install(plugin_id, name, sha256, user):
    checked(ID, plugin_id, "id")
    checked(NAME, name, "name")
    checked(SHA256, sha256, "sha256")
    checked(USER, user, "user")


def install(plugin_id, name, sha256, user, data):
    check_install(plugin_id, name, sha256, user)
    if len(data) > MAX_ZIP:
        raise Refused("package too large")
    if hashlib.sha256(data).hexdigest() != sha256:
        raise Refused("sha256 mismatch")
    archive, entries = open_package(data)
    base = open_base(create=True)
    try:
        held = lock(base)
        try:
            folder = open_plugin(base, plugin_id, create=True)
            try:
                return install_in(folder, archive, entries, plugin_id, name, sha256, user)
            finally:
                os.close(folder)
        finally:
            os.close(held)
    finally:
        os.close(base)


def install_in(folder, archive, entries, plugin_id, name, sha256, user):
    state = read_state(folder, plugin_id)
    if (
        state is not None
        and state["state"] == "installed"
        and state["sha256"] == sha256
        and has_folder(folder, "files")
    ):
        return {"state": "installed", "skipped": True}
    with os.scandir(folder) as found:
        leftovers = [
            entry.name for entry in found if entry.name.startswith((".new-", ".old-", ".state."))
        ]
    for leftover in leftovers:
        remove_tree(folder, leftover)
    staging = ".new-" + sha256
    staged = open_folder(folder, staging, 0o755)
    try:
        unpack(archive, entries, staged)
        env = environment(plugin_id, name, sha256, user)
        code, output, _ = run_script("install.sh", staged, env, INSTALL_SECONDS)
    except BaseException:
        os.close(staged)
        remove_tree(folder, staging)
        raise
    os.close(staged)
    has_files = has_folder(folder, "files")
    kept = state.get("installedSha256") if state is not None and has_files else None
    if code != 0 and kept is not None:
        # The version that installed stays, for a later removal to run its uninstall.sh.
        remove_tree(folder, staging)
        write_state(folder, record_of(plugin_id, name, sha256, "failed", code, output, kept))
        return {"state": "failed", "exitCode": code, "output": output}
    # Kept even when its install.sh failed, which may have done half its work: a later
    # removal runs this package's uninstall.sh.
    old = None
    if has_files:
        old = ".old-" + secrets.token_hex(8)
        os.rename("files", old, src_dir_fd=folder, dst_dir_fd=folder)
    os.rename(staging, "files", src_dir_fd=folder, dst_dir_fd=folder)
    if code == 0:
        record = record_of(plugin_id, name, sha256, "installed", 0, output, sha256)
    else:
        record = record_of(plugin_id, name, sha256, "failed", code, output, None)
    write_state(folder, record)
    if old is not None:
        try:
            remove_tree(folder, old)
        except (OSError, Refused):
            pass
    if code != 0:
        return {"state": "failed", "exitCode": code, "output": output}
    return {"state": "installed"}


def remove(plugin_id, user):
    checked(ID, plugin_id, "id")
    checked(USER, user, "user")
    base = open_base(create=False)
    if base is None:
        return {"state": "removed"}
    try:
        held = lock(base)
        try:
            place = place_of(base)
            try:
                folder = open_plugin(base, plugin_id, create=False)
            except Refused:
                # Not a plugin folder of ours: deleted without running anything in it.
                folder = None
            answer = {"state": "removed"}
            if folder is not None:
                try:
                    answer = uninstall(folder, plugin_id, user)
                    # The package first: when it cannot go, state.json stays to list it.
                    remove_tree(folder, "files", place)
                finally:
                    os.close(folder)
            remove_tree(base, plugin_id, place)
            return answer
        finally:
            os.close(held)
    finally:
        os.close(base)


def uninstall(folder, plugin_id, user):
    """Runs files/uninstall.sh if the package has one."""
    try:
        files = os.open("files", FOLDER, dir_fd=folder)
    except OSError:
        return {"state": "removed"}
    try:
        try:
            info = os.stat("uninstall.sh", dir_fd=files, follow_symlinks=False)
        except OSError:
            return {"state": "removed"}
        if not stat.S_ISREG(info.st_mode):
            return {"state": "removed"}
        state = read_state(folder, plugin_id) or {}
        # The package in files/: the one that installed, or a failed first install's own.
        sha256 = state.get("installedSha256") or state.get("sha256", "")
        env = environment(plugin_id, state.get("name", ""), sha256, user)
        code, output, _ = run_script("uninstall.sh", files, env, UNINSTALL_SECONDS)
    finally:
        os.close(files)
    if code == 0:
        return {"state": "removed"}
    return {"state": "uninstallFailed", "exitCode": code, "output": output}


def ignore_hangup(*_):
    pass


def main(arguments, stdin=None, stdout=None):
    stdin = stdin if stdin is not None else sys.stdin.buffer
    stdout = stdout if stdout is not None else sys.stdout.buffer
    operation = arguments[0] if arguments else ""
    try:
        if OWNER is not None and os.geteuid() != 0:
            raise Refused("not root")
        os.umask(0o077)
        # A closed connection must not stop an install halfway; a handler, unlike SIG_IGN,
        # is not passed on to the scripts.
        signal.signal(signal.SIGHUP, ignore_hangup)
        if operation == "status" and len(arguments) == 1:
            result = status()
        elif operation == "install" and len(arguments) == 5:
            check_install(*arguments[1:])
            result = install(*arguments[1:], read_package(stdin))
        elif operation == "remove" and len(arguments) == 3:
            result = remove(*arguments[1:])
        else:
            raise Refused("operation")
    except Refused as refusal:
        sys.stderr.write("refused: %s\n" % refusal)
        return 3
    except Exception as error:
        sys.stderr.write("%s: %s\n" % (type(error).__name__, error))
        return 1
    try:
        stdout.write(json.dumps(result, separators=(",", ":")).encode("ascii") + b"\n")
        stdout.flush()
    except BrokenPipeError:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
