"""Checks that macOS binaries run on the oldest macOS the app supports.

  check-macos-binary.py binary <file> <macos>   minimum version <= <macos>, and no imported
                                                function the SDK headers mark as newer
  check-macos-binary.py app <App.app>           every Mach-O in the bundle has a minimum version
                                                <= the bundle's LSMinimumSystemVersion

Exits 1 and names each problem when one is found.
"""

import os
import plistlib
import re
import struct
import subprocess
import sys

LC_VERSION_MIN_MACOSX = 0x24
LC_BUILD_VERSION = 0x32
PLATFORM_MACOS = 1
FAT_MAGICS = {0xCAFEBABE: (">", 20), 0xCAFEBABF: (">", 32)}
# Magic as read big-endian -> byte order of the slice.
THIN_MAGICS = {0xCFFAEDFE: "<", 0xFEEDFACF: ">"}


def version(text):
    parts = [int(part) for part in text.split(".")]
    return tuple(parts + [0] * (3 - len(parts)))[:3]


def shown(value):
    return ".".join(str(part) for part in value).removesuffix(".0")


def decode(packed):
    return (packed >> 16, (packed >> 8) & 0xFF, packed & 0xFF)


def thin_minimum(data, offset):
    """Minimum macOS of one 64-bit Mach-O slice, or None without a version load command."""
    endian = THIN_MAGICS.get(struct.unpack_from(">I", data, offset)[0])
    if endian is None:
        return None
    ncmds = struct.unpack_from(endian + "I", data, offset + 16)[0]
    cursor = offset + 32
    for _ in range(ncmds):
        cmd, size = struct.unpack_from(endian + "II", data, cursor)
        if cmd == LC_BUILD_VERSION:
            platform, minos = struct.unpack_from(endian + "II", data, cursor + 8)
            if platform == PLATFORM_MACOS:
                return decode(minos)
        elif cmd == LC_VERSION_MIN_MACOSX:
            return decode(struct.unpack_from(endian + "I", data, cursor + 8)[0])
        cursor += size
    return None


def minimum(path):
    """The highest minimum macOS among the file's slices; None when it is not a Mach-O."""
    with open(path, "rb") as handle:
        data = handle.read()
    if len(data) < 32:
        return None
    magic = struct.unpack_from(">I", data, 0)[0]
    if magic in FAT_MAGICS:
        endian, entry = FAT_MAGICS[magic]
        count = struct.unpack_from(">I", data, 4)[0]
        found = []
        for index in range(count):
            base = 8 + index * entry
            offset = struct.unpack_from(">Q" if entry == 32 else ">I", data, base + 8)[0]
            value = thin_minimum(data, offset)
            if value:
                found.append(value)
        return max(found) if found else (0, 0, 0)
    if magic in THIN_MAGICS:
        return thin_minimum(data, 0) or (0, 0, 0)
    return None


AVAILABILITY = re.compile(
    r"macos\((\d+)(?:\.(\d+))?\)|macosx\((\d+)(?:\.(\d+))?\)|__MAC_(\d+)_(\d+)|MAC_OS_VERSION_(\d+)_(\d+)"
)


def newer_imports(path, floor):
    """Imported C functions whose SDK declaration needs a macOS newer than floor."""
    names = {
        line.strip().lstrip("_")
        for line in subprocess.check_output(["nm", "-u", path], text=True).split()
        if re.fullmatch(r"_[A-Za-z_]\w*", line.strip())
    }
    if not names:
        return {}
    sdk = subprocess.check_output(["xcrun", "--sdk", "macosx", "--show-sdk-path"], text=True).strip()
    roots = [os.path.join(sdk, "usr/include")]
    frameworks = os.path.join(sdk, "System/Library/Frameworks")
    roots += [os.path.join(frameworks, name, "Headers") for name in sorted(os.listdir(frameworks))]
    call = re.compile(r"\b(" + "|".join(re.escape(name) for name in sorted(names)) + r")\s*\(")
    found = {}
    for root in roots:
        for folder, _, files in os.walk(root):
            for name in files:
                if not name.endswith(".h"):
                    continue
                with open(os.path.join(folder, name), errors="replace") as handle:
                    lines = handle.read().split("\n")
                for index, line in enumerate(lines):
                    match = call.search(line)
                    if not match:
                        continue
                    window = " ".join(lines[max(0, index - 2) : index + 2])
                    versions = [
                        version(".".join(group for group in hit.groups() if group is not None))
                        for hit in AVAILABILITY.finditer(window)
                    ]
                    if versions and min(versions) > floor:
                        header = os.path.relpath(os.path.join(folder, name), sdk)
                        found.setdefault(match.group(1), set()).add(f"macOS {shown(min(versions))} ({header})")
    return found


def check_binary(path, floor):
    problems = []
    value = minimum(path)
    if value is None:
        problems.append(f"{path} is not a Mach-O file")
    elif value > floor:
        problems.append(f"{path} needs macOS {shown(value)}, newer than {shown(floor)}")
    for name, where in sorted(newer_imports(path, floor).items()):
        problems.append(f"{path} imports {name}, which needs {', '.join(sorted(where))}")
    return problems


def check_app(app):
    with open(os.path.join(app, "Contents/Info.plist"), "rb") as handle:
        floor = version(plistlib.load(handle)["LSMinimumSystemVersion"])
    problems = []
    checked = 0
    for folder, _, files in os.walk(app):
        for name in files:
            path = os.path.join(folder, name)
            if os.path.islink(path):
                continue
            value = minimum(path)
            if value is None:
                continue
            checked += 1
            if value > floor:
                problems.append(f"{os.path.relpath(path, app)} needs macOS {shown(value)}, newer than {shown(floor)}")
    return problems, checked, floor


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "binary":
        problems = check_binary(sys.argv[2], version(sys.argv[3]))
        summary = f"{sys.argv[2]} runs on macOS {sys.argv[3]}"
    elif len(sys.argv) == 3 and sys.argv[1] == "app":
        problems, checked, floor = check_app(sys.argv[2])
        summary = f"{checked} binaries run on macOS {shown(floor)}"
    else:
        sys.exit(__doc__)
    if problems:
        print("\n".join(problems), file=sys.stderr)
        sys.exit(1)
    print(summary)


if __name__ == "__main__":
    main()
