"""Render ordered source recipes, format them and express the result as a patch."""

import difflib
import hashlib
import platform
import subprocess
import sys
from pathlib import Path

FORMATTED_SUFFIXES = (".cc", ".mm", ".h")


def digest(payload):
    return hashlib.sha256(payload).hexdigest()


def formatter(source):
    """Return the checkout's pinned clang-format for the current host."""
    if sys.platform == "win32":
        relative = "buildtools/win-format/clang-format.exe"
    elif sys.platform == "darwin":
        arm = platform.machine().lower() in {"arm64", "aarch64"}
        relative = "buildtools/" + ("mac_arm64-format" if arm else "mac-format") + "/clang-format"
    else:
        relative = "buildtools/linux64-format/clang-format"
    tool = Path(source) / relative
    if tool.is_symlink() or not tool.is_file():
        raise ValueError("The checkout's pinned clang-format is missing: " + relative)
    return tool


def format_text(tool, source, path, text):
    output = subprocess.run(
        [str(tool), "--style=file", "--assume-filename=" + str(Path(source) / path)],
        input=text.encode("utf-8"), capture_output=True, check=True).stdout
    if text.strip() and not output.strip():
        raise ValueError("Formatter discarded a nonempty source: " + path)
    # Identical to text-mode decoding, without Windows newline translation on input.
    return output.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")


def render(additions, recipes, originals, source, tool=None):
    """Apply every recipe in order on top of the additions and original texts."""
    result = dict(additions)
    for recipe in recipes:
        for path in recipe.PATHS:
            before = result[path] if path in result else originals[path]
            result[path] = recipe.apply(path, before)
    tool = tool or formatter(source)
    preserve_endings = {path for recipe in recipes
                        for path in getattr(recipe, "PRESERVE_TRAILING_NEWLINES", ())}
    preserve_formatting = {path for recipe in recipes
                           for path in getattr(recipe, "PRESERVE_FORMATTING", ())}
    for path, text in result.items():
        if path.endswith(FORMATTED_SUFFIXES) and path not in preserve_formatting:
            result[path] = format_text(tool, source, path, text)
            if path in preserve_endings and path in originals:
                original = originals[path]
                result[path] = result[path].rstrip("\n") + original[len(original.rstrip("\n")):]
            elif path not in originals:
                result[path] = result[path].rstrip("\n") + "\n"
    return result


def make_patch(before, after):
    chunks, records = [], []
    for path, text in sorted(after.items()):
        previous = before.get(path)
        if previous == text:
            continue
        chunks.append(f"diff --git a/{path} b/{path}\n")
        if previous is None:
            chunks.append("new file mode 100644\n")
        chunks.extend(difflib.unified_diff(
            (previous or "").splitlines(True), text.splitlines(True),
            fromfile="a/" + path if previous is not None else "/dev/null",
            tofile="b/" + path))
        records.append({"path": path,
                        "before_sha256": digest(previous.encode()) if previous is not None else None,
                        "after_sha256": digest(text.encode())})
    return "".join(chunks), records


def read_text(path):
    return Path(path).read_text(encoding="utf-8")


def write_new_text(path, text):
    with Path(path).open("xb") as output:
        output.write(text.encode("utf-8"))
