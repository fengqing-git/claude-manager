"""Gets Claude Desktop's start ready, as the account's own Linux user: Claude Manager's plugin
for the Code tab under ~/.cache/cm-desktop, and Claude Manager's entries among the Chat tab's
MCP servers in ~/.config/Claude/claude_desktop_config.json.

Reads one JSON request on stdin and answers one JSON line. Folders are opened without
following links; files are written whole and put in place with rename(2). Every other key and
server in the config file stays as it is; a file that is not a JSON object is left alone.
"""

import errno
import json
import os
import pwd
import re
import secrets
import shutil
import stat
import sys

MAX_REQUEST = 1024 * 1024
MAX_CONFIG_BYTES = 4 * 1024 * 1024
MAX_PLUGIN_FILE = 256 * 1024
MAX_PLUGIN_ENTRIES = 32
PLUGIN_NAME = re.compile(r"plugin-[0-9a-f]{16}")
PART = re.compile(r"[A-Za-z0-9._-]{1,64}")
CACHE = (".cache", "cm-desktop")
CONFIG = (".config", "Claude")
CONFIG_NAME = "claude_desktop_config.json"
PLUGIN_PREFIX = "plugin-"
SCRATCH_PREFIX = ".scratch-"
APP = "claude-desktop"


class Refused(Exception):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


def open_folder(parent, name, create):
    """The folder `name` in `parent` (a descriptor), a real folder of this user; None when it
    is missing and `create` is false."""
    if create:
        try:
            os.mkdir(name, 0o700, dir_fd=parent)
        except FileExistsError:
            pass
    try:
        folder = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    except FileNotFoundError:
        return None
    except OSError as error:
        if error.errno in (errno.ELOOP, errno.ENOTDIR):
            raise Refused("folder") from None
        raise
    if os.fstat(folder).st_uid != os.getuid():
        os.close(folder)
        raise Refused("owner")
    return folder


def open_path(home, parts, create):
    folder = os.open(home, os.O_RDONLY | os.O_DIRECTORY)
    for part in parts:
        try:
            inner = open_folder(folder, part, create)
        finally:
            os.close(folder)
        if inner is None:
            return None
        folder = inner
    return folder


def read_all(descriptor, limit):
    chunks = []
    size = 0
    while size <= limit:
        chunk = os.read(descriptor, 65536)
        if not chunk:
            break
        chunks.append(chunk)
        size += len(chunk)
    return b"".join(chunks)


def write_all(descriptor, data):
    view = memoryview(data)
    while view:
        view = view[os.write(descriptor, view):]


# The plugin.


def plugin_files(plugin):
    name = plugin.get("name") if isinstance(plugin, dict) else None
    files = plugin.get("files") if isinstance(plugin, dict) else None
    if not isinstance(name, str) or not PLUGIN_NAME.fullmatch(name):
        raise ValueError("the plugin's name is not plugin-<hash>")
    if not isinstance(files, dict) or not 0 < len(files) <= MAX_PLUGIN_ENTRIES:
        raise ValueError("the plugin has no files, or too many")
    checked = {}
    for path, text in files.items():
        parts = tuple(path.split("/")) if isinstance(path, str) else ()
        is_plain = parts and all(PART.fullmatch(part) and part not in (".", "..") for part in parts)
        if not is_plain or not isinstance(text, str) or len(text) > MAX_PLUGIN_FILE:
            raise ValueError("a plugin file has no plain relative path or is too large")
        checked[parts] = text.encode("utf-8")
    return name, checked


def read_tree(folder, prefix, found):
    """Adds the files under `folder` to `found`; false unless everything there is as
    `write_tree` leaves it."""
    if stat.S_IMODE(os.fstat(folder).st_mode) != 0o700:
        return False
    for name in os.listdir(folder):
        if len(found) >= MAX_PLUGIN_ENTRIES:
            return False
        path = prefix + (name,)
        metadata = os.stat(name, dir_fd=folder, follow_symlinks=False)
        if stat.S_ISDIR(metadata.st_mode):
            inner = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=folder)
            try:
                if not read_tree(inner, path, found):
                    return False
            finally:
                os.close(inner)
        elif stat.S_ISREG(metadata.st_mode):
            if stat.S_IMODE(metadata.st_mode) != 0o600 or metadata.st_size > MAX_PLUGIN_FILE:
                return False
            descriptor = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
            try:
                found[path] = read_all(descriptor, MAX_PLUGIN_FILE)
            finally:
                os.close(descriptor)
        else:
            return False
    return True


def holds(cache, name, files):
    """Whether the folder `name` holds exactly `files`, as this helper writes them."""
    try:
        root = open_folder(cache, name, False)
    except Refused:
        return False
    if root is None:
        return False
    try:
        found = {}
        return read_tree(root, (), found) and found == files
    except OSError:
        return False
    finally:
        os.close(root)


def write_file(root, parts, data):
    opened = []
    folder = root
    try:
        for part in parts[:-1]:
            folder = open_folder(folder, part, True)
            opened.append(folder)
            os.fchmod(folder, 0o700)
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
        descriptor = os.open(parts[-1], flags, 0o600, dir_fd=folder)
        try:
            os.fchmod(descriptor, 0o600)
            write_all(descriptor, data)
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
    finally:
        for descriptor in opened:
            os.close(descriptor)


def write_tree(cache, name, files):
    """Writes `files` into a scratch folder, then swaps it in as `name`."""
    scratch = SCRATCH_PREFIX + secrets.token_hex(8)
    os.mkdir(scratch, 0o700, dir_fd=cache)
    root = os.open(scratch, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=cache)
    try:
        os.fchmod(root, 0o700)
        for parts, data in sorted(files.items()):
            write_file(root, parts, data)
    finally:
        os.close(root)
    try:
        os.rename(scratch, name, src_dir_fd=cache, dst_dir_fd=cache)
    except OSError as error:
        if error.errno not in (errno.EEXIST, errno.ENOTEMPTY, errno.EISDIR, errno.ENOTDIR):
            raise
        # Whatever holds the name goes aside and is removed with the other leftovers.
        aside = SCRATCH_PREFIX + secrets.token_hex(8)
        os.rename(name, aside, src_dir_fd=cache, dst_dir_fd=cache)
        os.rename(scratch, name, src_dir_fd=cache, dst_dir_fd=cache)
    os.fsync(cache)


def remove(parent, name):
    try:
        metadata = os.stat(name, dir_fd=parent, follow_symlinks=False)
    except FileNotFoundError:
        return
    if not stat.S_ISDIR(metadata.st_mode):
        os.unlink(name, dir_fd=parent)
        return
    folder = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    try:
        for entry in os.listdir(folder):
            remove(folder, entry)
    finally:
        os.close(folder)
    os.rmdir(name, dir_fd=parent)


def remove_others(cache, keep):
    """Removes every plugin folder and leftover but `keep`; how many went."""
    removed = 0
    for name in os.listdir(cache):
        if name == keep or not name.startswith((PLUGIN_PREFIX, SCRATCH_PREFIX)):
            continue
        remove(cache, name)
        removed += 1
    return removed


def prepare_plugin(home, plugin):
    """The plugin's folder (or None) and how many old folders were removed."""
    if plugin is None:
        cache = open_path(home, CACHE, False)
        if cache is None:
            return None, 0
        try:
            return None, remove_others(cache, None)
        finally:
            os.close(cache)
    name, files = plugin_files(plugin)
    cache = open_path(home, CACHE, True)
    try:
        os.fchmod(cache, 0o700)
        if not holds(cache, name, files):
            write_tree(cache, name, files)
        removed = remove_others(cache, name)
    finally:
        os.close(cache)
    return os.path.join(home, *CACHE, name), removed


# The Chat tab's MCP servers.


def app_running():
    """Whether Claude Desktop runs as this user: it may write the file itself meanwhile."""
    program = shutil.which(APP)
    if program is None:
        return False
    program = os.path.realpath(program)
    user = os.getuid()
    try:
        processes = os.listdir("/proc")
    except OSError:
        return False
    for process in processes:
        if not process.isdigit():
            continue
        try:
            if os.stat("/proc/" + process).st_uid != user:
                continue
            if os.readlink("/proc/" + process + "/exe") == program:
                return True
        except OSError:
            continue
    return False


def identity(metadata):
    return (
        metadata.st_dev,
        metadata.st_ino,
        metadata.st_size,
        metadata.st_mtime_ns,
        metadata.st_ctime_ns,
    )


def current_identity(folder):
    try:
        return identity(os.stat(CONFIG_NAME, dir_fd=folder, follow_symlinks=False))
    except FileNotFoundError:
        return None


def read_config(folder):
    """The file's bytes, identity and permission bits; None when there is no file."""
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_NOCTTY
    try:
        descriptor = os.open(CONFIG_NAME, flags, dir_fd=folder)
    except FileNotFoundError:
        return None
    except OSError as error:
        if error.errno in (errno.ELOOP, errno.ENXIO, errno.EOPNOTSUPP):
            raise Refused("unsupported") from None
        raise
    try:
        metadata = os.fstat(descriptor)
        if not stat.S_ISREG(metadata.st_mode):
            raise Refused("unsupported")
        if metadata.st_size > MAX_CONFIG_BYTES:
            raise Refused("malformed")
        data = read_all(descriptor, MAX_CONFIG_BYTES)
        if len(data) > MAX_CONFIG_BYTES:
            raise Refused("malformed")
        return data, identity(metadata), stat.S_IMODE(metadata.st_mode)
    finally:
        os.close(descriptor)


def write_config(folder, config, found, mode):
    text = json.dumps(config, indent=2, ensure_ascii=False) + "\n"
    scratch = "." + CONFIG_NAME + ".cm-" + secrets.token_hex(8)
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
    descriptor = os.open(scratch, flags, 0o600, dir_fd=folder)
    try:
        try:
            os.fchmod(descriptor, mode)
            write_all(descriptor, text.encode("utf-8"))
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
        if current_identity(folder) != found:
            raise Refused("changed")
        os.rename(scratch, CONFIG_NAME, src_dir_fd=folder, dst_dir_fd=folder)
    except BaseException:
        try:
            os.unlink(scratch, dir_fd=folder)
        except FileNotFoundError:
            pass
        raise
    os.fsync(folder)


def is_ours(name, entry, prefix, bridge):
    return (
        name.startswith(prefix)
        and isinstance(entry, dict)
        and entry.get("command") == bridge
        and isinstance(entry.get("args"), list)
        and entry["args"][:1] == ["connect"]
    )


def merge(servers, wanted, prefix, bridge):
    """`servers` with ours replaced by `wanted`, in place, new ones last; and how many of
    `wanted` a server of the user's own holds the name of."""
    merged = {}
    for name, entry in servers.items():
        if not is_ours(name, entry, prefix, bridge):
            merged[name] = entry
        elif name in wanted:
            merged[name] = wanted[name]
    conflicts = 0
    for name, entry in wanted.items():
        if name not in merged:
            merged[name] = entry
        elif not is_ours(name, servers.get(name), prefix, bridge):
            conflicts += 1
    return merged, conflicts


def chat_request(chat):
    prefix, bridge, wanted = chat.get("prefix"), chat.get("bridge"), chat.get("servers")
    is_valid = (
        isinstance(prefix, str)
        and prefix
        and isinstance(bridge, str)
        and bridge.startswith("/")
        and isinstance(wanted, dict)
        and all(
            isinstance(name, str) and name.startswith(prefix) and is_ours(name, entry, prefix, bridge)
            for name, entry in wanted.items()
        )
    )
    if not is_valid:
        raise ValueError("the Chat tab's servers are not Claude Manager's")
    return prefix, bridge, wanted


def merge_chat(home, chat):
    prefix, bridge, wanted = chat_request(chat)
    if app_running():
        return "running", 0
    folder = open_path(home, CONFIG, bool(wanted))
    if folder is None:
        return "current", 0
    try:
        found = read_config(folder)
        if found is None:
            config, servers, was, mode = {}, {}, None, 0o600
        else:
            data, was, mode = found
            try:
                config = json.loads(data.decode("utf-8"))
            except ValueError:
                return "malformed", 0
            servers = config.get("mcpServers", {}) if isinstance(config, dict) else None
            if not isinstance(servers, dict):
                return "malformed", 0
        merged, conflicts = merge(servers, wanted, prefix, bridge)
        if list(merged.items()) == list(servers.items()):
            return "current", conflicts
        config["mcpServers"] = merged
        write_config(folder, config, was, mode)
        return "written", conflicts
    finally:
        os.close(folder)


def main(home=None):
    raw = sys.stdin.buffer.read(MAX_REQUEST + 1)
    if len(raw) > MAX_REQUEST:
        raise ValueError("the request is too large")
    request = json.loads(raw)
    if not isinstance(request, dict):
        raise ValueError("the request is not an object")
    if home is None:
        home = pwd.getpwuid(os.getuid()).pw_dir
    answer = {"plugin": None}
    try:
        answer["plugin"], answer["removed"] = prepare_plugin(home, request.get("plugin"))
    except Refused as refused:
        answer["plugin_problem"] = refused.reason
    except OSError:
        answer["plugin_problem"] = "failed"
    chat = request.get("chat")
    if chat is None:
        answer["chat"] = "skipped"
    else:
        if not isinstance(chat, dict):
            raise ValueError("the Chat tab's request is not an object")
        try:
            answer["chat"], answer["conflicts"] = merge_chat(home, chat)
        except Refused as refused:
            answer["chat"] = refused.reason
        except OSError:
            answer["chat"] = "failed"
    sys.stdout.write(json.dumps(answer, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
