"""Validate the ownership, source pins and child environment of a checkout."""

import hashlib
import json
import os
import re
import stat
import subprocess
from contextlib import contextmanager
from pathlib import Path

CHROMIUM = "https://chromium.googlesource.com/chromium/src.git"
DEPOT = "https://chromium.googlesource.com/chromium/tools/depot_tools.git"
OWNER = "claude-manager/browser-prepare-v1"
MARKER = ".cm-browser-prepare.json"
MAX_JSON = 65536


class PreparationError(RuntimeError):
    pass


def read_json(path):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > MAX_JSON:
        raise PreparationError(f"Expected a small ordinary JSON file: {path}")
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, UnicodeError) as error:
        raise PreparationError(f"Invalid JSON: {path}") from error


def load_lock(path):
    lock = read_json(path)
    if not isinstance(lock, dict) or lock.get("schema_version") != 1 or lock.get("chromium_repository") != CHROMIUM:
        raise PreparationError("Unsupported source lock or non-official Chromium repository")
    depot = lock.get("depot_tools", {})
    if not isinstance(depot, dict) or depot.get("repository") != DEPOT:
        raise PreparationError("Only the official depot_tools repository is allowed")
    pins = [depot.get("revision", "")]
    platforms = lock.get("platforms", {})
    if not isinstance(platforms, dict) or set(platforms) != {"macos-arm64", "windows-x64"}:
        raise PreparationError("The lock must describe exactly the supported platforms")
    for platform, target in platforms.items():
        if not isinstance(target, dict):
            raise PreparationError("Platform source pins must be objects")
        expected = ("mac", "arm64", "Mac") if platform == "macos-arm64" else ("win", "x64", "Windows")
        if (target.get("target_os"), target.get("target_cpu")) != expected[:2]:
            raise PreparationError("Platform and target architecture do not match")
        if not re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", target.get("version", "")):
            raise PreparationError("The Chromium version is invalid")
        metadata = "https://chromiumdash.appspot.com/fetch_releases?channel=Stable&platform=" + expected[2] + "&num=1"
        if target.get("release_metadata") != metadata:
            raise PreparationError("Only the official stable release metadata is allowed")
        pins.append(target.get("revision", ""))
    if any(not re.fullmatch(r"[0-9a-f]{40}", pin) for pin in pins):
        raise PreparationError("All source revisions must be complete lowercase commit hashes")
    return lock, hashlib.sha256(path.read_bytes()).hexdigest()


def checked_path(path):
    path = Path(path).expanduser().absolute()
    if ".." in path.parts:
        raise PreparationError("Parent traversal is not allowed")
    for component in [*reversed(path.parents), path]:
        attributes = getattr(component.lstat(), "st_file_attributes", 0) if component.exists() or component.is_symlink() else 0
        if component.is_symlink() or attributes & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400):
            raise PreparationError(f"Symlink paths are not allowed: {component}")
        if component.exists() and not component.is_dir():
            raise PreparationError(f"Expected a directory: {component}")
    return path


def checkout_paths(repository, platform, requested=None):
    root = checked_path(Path(repository) / "target" / "browser-engine")
    work = checked_path(requested if requested is not None else root / platform)
    if work.parent != root or not re.fullmatch(r"[a-z0-9][a-z0-9._-]{0,63}", work.name):
        raise PreparationError("Choose a direct child of target/browser-engine with a simple name")
    if any(character.isspace() or character in '&|<>^%!"' for character in str(work)):
        raise PreparationError("Chromium checkout paths must not contain whitespace or shell metacharacters")
    return root, work


def assert_owned(directory, expected):
    checked_path(directory)
    if not directory.exists() or not any(directory.iterdir()):
        return False
    if read_json(directory / MARKER) != expected:
        raise PreparationError(f"Foreign or conflicting checkout: {directory}")
    return True


def markers(platform, lock_hash):
    return (
        {"owner": OWNER, "kind": "budget-root"},
        {"owner": OWNER, "kind": "checkout", "platform": platform, "source_lock_sha256": lock_hash},
    )


def atomic_json(path, data):
    if path.is_symlink():
        raise PreparationError(f"Refusing a symlink receipt: {path}")
    payload = (json.dumps(data, indent=2, sort_keys=True) + "\n").encode("utf-8")
    temporary = path.with_name(path.name + ".new")
    with temporary.open("xb") as output:
        output.write(payload)
        output.flush()
        os.fsync(output.fileno())
    os.replace(temporary, path)


def initialize(root, work, platform, lock_hash):
    root_marker, work_marker = markers(platform, lock_hash)
    for directory, expected in ((root, root_marker), (work, work_marker)):
        if not assert_owned(directory, expected):
            directory.mkdir(parents=True, exist_ok=True)
            atomic_json(directory / MARKER, expected)


@contextmanager
def preparation_lock(root):
    path = root / ".prepare.lock"
    try:
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except FileExistsError as error:
        raise PreparationError("A preparation lock already exists; inspect it before retrying") from error
    identity = os.fstat(descriptor)
    try:
        os.write(descriptor, f"{os.getpid()}\n".encode("ascii"))
        yield
    finally:
        os.close(descriptor)
        current = path.lstat()
        if current.st_ino != identity.st_ino or current.st_dev != identity.st_dev:
            raise PreparationError("The preparation lock was replaced; it was preserved")
        path.unlink()


def child_environment(root, depot):
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    for name in ("GCLIENT_FILE", "GCLIENT_SUPPRESS_SYNC", "GCLIENT_SHARED_BUCKET"):
        environment.pop(name, None)
    cache = root / "tool-cache"
    environment.update({
        "PATH": str(depot) + os.pathsep + environment.get("PATH", ""),
        "DEPOT_TOOLS_UPDATE": "0",
        "DEPOT_TOOLS_METRICS": "0",
        "DEPOT_TOOLS_WIN_TOOLCHAIN": "0",
        "PYTHONDONTWRITEBYTECODE": "1",
        "VPYTHON_VIRTUALENV_ROOT": str(cache / "vpython"),
        "CIPD_CACHE_DIR": str(cache / "cipd"),
        "XDG_CACHE_HOME": str(cache / "xdg"),
        "TMPDIR": str(cache / "tmp"),
        "TEMP": str(cache / "tmp"),
        "TMP": str(cache / "tmp"),
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_COUNT": "1",
        "GIT_CONFIG_KEY_0": "core.hooksPath",
        "GIT_CONFIG_VALUE_0": os.devnull,
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_ALLOW_PROTOCOL": "https",
    })
    return environment


def git_output(git, directory, arguments, environment):
    result = subprocess.run(
        [git, *arguments], cwd=directory, env=environment,
        capture_output=True, text=True, check=True,
    )
    return result.stdout.strip()


def verify_checkout(git, directory, repository, revision, environment):
    checked_path(directory)
    metadata = directory / ".git"
    if metadata.is_symlink() or not metadata.is_dir():
        raise PreparationError(f"Not an ordinary independent Git checkout: {directory}")
    root = git_output(git, directory, ["rev-parse", "--show-toplevel"], environment)
    if Path(root).resolve() != directory.resolve():
        raise PreparationError("Git checkout root differs from its managed directory")
    if git_output(git, directory, ["config", "--get-all", "remote.origin.url"], environment) != repository:
        raise PreparationError("Git origin differs from the official source lock")
    if git_output(git, directory, ["rev-parse", "HEAD"], environment) != revision:
        raise PreparationError("Existing checkout revision differs from the source lock")
    if git_output(git, directory, ["status", "--porcelain", "--untracked-files=no"], environment):
        raise PreparationError("Tracked checkout files have local modifications")
    if git_output(git, directory, ["rev-parse", "--is-shallow-repository"], environment) != "true":
        raise PreparationError("Only shallow source checkouts are accepted")
