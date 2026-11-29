"""Where each MCP server of a tab's session is configured, for the chat view's list of servers.

Sent after notes.py, just before bridge.py. Reads only where Claude Code documents MCP servers
(`.claude.json` for the user and local scopes, a project's `.mcp.json`) and the `--mcp-config`
the tab's `claude` started with, and passes on each server's name and where it is set: never a
command, URL, header or variable. The plugin asks the session itself how each one stands.
"""

import json
import os
import re
import stat
import threading

# What Claude Manager puts in Linux for the servers it serves (docs/mcp.md): `connect builtin:<x>`
# for its own, any other id for one this computer shares.
MCP_HELPER = "/usr/local/libexec/cm/cm-mcp"
MAX_MCP_SETTINGS = 32 * 1024 * 1024
MAX_MCP_JSON = 1024 * 1024
MAX_MCP_SERVERS = 64
MAX_MCP_NAME = 200
MAX_MCP_LAUNCH_CONFIGS = 8
MAX_MCP_CMDLINE = 1024 * 1024
MCP_CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff]")


def is_mcp_name(value):
    return isinstance(value, str) and 1 <= len(value) <= MAX_MCP_NAME and not MCP_CONTROL.search(value)


def mcp_json(path, limit):
    """A JSON object from a regular file of at most `limit` bytes; None for anything else."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
    except OSError:
        return None
    try:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
            return None
        chunks, size = [], 0
        while size <= limit:
            chunk = os.read(descriptor, 1024 * 1024)
            if not chunk:
                break
            chunks.append(chunk)
            size += len(chunk)
    except OSError:
        return None
    finally:
        os.close(descriptor)
    if size > limit:
        return None
    try:
        value = json.loads(b"".join(chunks))
    except (ValueError, RecursionError):
        return None
    return value if isinstance(value, dict) else None


def mcp_source(entry, scope):
    """`cm` for Claude Manager's own server, `host` for one this computer shares, else the scope."""
    if isinstance(entry, dict) and entry.get("command") == MCP_HELPER:
        args = entry.get("args")
        if isinstance(args, list) and len(args) >= 2 and args[0] == "connect" and isinstance(args[1], str):
            return "cm" if args[1].startswith("builtin:") else "host"
    return scope


def project_root(cwd):
    """The folder Claude Code takes as the project: the nearest with `.git`, else `cwd` itself."""
    folder = cwd
    while True:
        if os.path.lexists(os.path.join(folder, ".git")):
            return folder
        parent = os.path.dirname(folder)
        if parent == folder:
            return cwd
        folder = parent


def launch_configs(arguments, cwd):
    """The `--mcp-config` values of a command line, each a JSON text or a file, as objects."""
    values = []
    index = 0
    while index < len(arguments) and len(values) < MAX_MCP_LAUNCH_CONFIGS:
        argument = arguments[index]
        index += 1
        if argument.startswith("--mcp-config="):
            values.append(argument.split("=", 1)[1])
        elif argument == "--mcp-config":
            while index < len(arguments) and not arguments[index].startswith("-"):
                values.append(arguments[index])
                index += 1
    configs = []
    for value in values[:MAX_MCP_LAUNCH_CONFIGS]:
        if value.lstrip().startswith("{"):
            try:
                parsed = json.loads(value)
            except (ValueError, RecursionError):
                parsed = None
        else:
            parsed = mcp_json(os.path.join(cwd, value), MAX_MCP_JSON)
        if isinstance(parsed, dict):
            configs.append(parsed)
    return configs


def configured_mcp_servers(settings_path, cwd, arguments):
    """Each server the configuration names, once, as `{name, source}`: the local scope first, then
    the project, the user and `--mcp-config`, as Claude Code ranks the first three."""
    found = {}

    def take(servers, scope):
        if not isinstance(servers, dict):
            return
        for name, entry in servers.items():
            if len(found) >= MAX_MCP_SERVERS:
                return
            if is_mcp_name(name) and name not in found:
                found[name] = mcp_source(entry, scope)

    settings = mcp_json(settings_path, MAX_MCP_SETTINGS) or {}
    projects = settings.get("projects")
    folders = list(dict.fromkeys((cwd, project_root(cwd))))
    for folder in folders:
        project = projects.get(folder) if isinstance(projects, dict) else None
        if isinstance(project, dict):
            take(project.get("mcpServers"), "local")
    for folder in folders:
        take((mcp_json(os.path.join(folder, ".mcp.json"), MAX_MCP_JSON) or {}).get("mcpServers"), "project")
    take(settings.get("mcpServers"), "user")
    for config in launch_configs(arguments, cwd):
        take(config.get("mcpServers"), "session")
    return [{"name": name, "source": source} for name, source in found.items()]


def claude_settings_path():
    folder = os.environ.get("CLAUDE_CONFIG_DIR")
    return os.path.join(folder, ".claude.json") if folder else os.path.join(os.path.expanduser("~"), ".claude.json")


def launch_of(pid, proc="/proc"):
    """The command line and folder of the tab's `claude`, where Linux tells; empty when not."""
    if pid is None:
        return [], None
    try:
        with open(os.path.join(proc, str(pid), "cmdline"), "rb") as source:
            raw = source.read(MAX_MCP_CMDLINE + 1)
        cwd = os.readlink(os.path.join(proc, str(pid), "cwd"))
    except OSError:
        return [], None
    if len(raw) > MAX_MCP_CMDLINE:
        return [], cwd
    return [part.decode("utf-8", "replace") for part in raw.split(b"\0") if part], cwd


def start_mcp_read(bridge):
    """Hands the plugin a `read_mcp` carrying what the configuration names, read off the stdin
    thread: `.claude.json` may be large."""

    def run():
        arguments, cwd = launch_of(bridge.plugin[0])
        try:
            configured = configured_mcp_servers(claude_settings_path(), cwd or os.getcwd(), arguments)
        except (OSError, ValueError):
            configured = []
        bridge.queue_command({"type": "read_mcp", "configured": configured})

    threading.Thread(target=run, daemon=True).start()
