#!/usr/bin/env python3
"""Initialize an unbooted account disk inside a private, offline maintenance VM."""

import ctypes
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import uuid

from cm_disk_boot import (Refused, require, safe_directory, replacement_plan, apply_references,
                          bios_core, remove_bios_core)


ENV = {"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"}
ROOT_TYPES = frozenset({"0fc63daf-8483-4772-8e79-3d69d8477de4",
                        "b921b045-1df0-41c3-af44-4c6f280d3fae",
                        "4f68bce3-e8cd-4db1-96e7-fbcaf984b709"})
EFI = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
BIOS = "21686148-6449-6e6f-744e-656564454649"
TOOLS = frozenset({"losetup", "sfdisk", "blockdev", "blkid", "e2fsck", "tune2fs",
                   "fatlabel", "fsck.vfat", "mount", "umount", "sync",
                   "grub-mkimage", "grub-editenv"})
LAST_TOOL = None
FAILED_TOOL = None
# GRUB needs well under 1 MiB here; anything larger is not the layout this script knows.
MAX_BIOS_BOOT_BYTES = 16 * 1024**2
# The Rust sparse-file contract checks this against Resources::DISK_GIB.1.
MAX_DISK_BYTES = 8192 * 1024**3


def command(arguments, *, data=None, pass_fds=(), timeout=180, codes=(0,)):
    global LAST_TOOL
    tool = Path(arguments[0]).name
    require(tool in TOOLS and arguments[0].startswith(("/usr/sbin/", "/usr/bin/")),
            "unexpected_filesystem_tool")
    LAST_TOOL = tool
    result = subprocess.run(arguments, input=data, stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, env=ENV, pass_fds=pass_fds,
                            timeout=timeout, check=False)
    require(result.returncode in codes, "filesystem_tool_failed")
    require(len(result.stdout) <= 8 * 1024 * 1024, "tool_output_limit")
    return result.stdout


def identifier(value):
    require(isinstance(value, str), "invalid_identifier")
    try:
        parsed = uuid.UUID(value)
    except ValueError:
        raise Refused("invalid_identifier") from None
    require(str(parsed) == value.lower() and parsed.int != 0, "invalid_identifier")
    return str(parsed)


def fat_identifier(value):
    require(isinstance(value, str)
            and re.fullmatch(r"[0-9a-fA-F]{4}-[0-9a-fA-F]{4}", value) is not None,
            "invalid_fat_identifier")
    return value.upper()


def partition_table(raw, device, length):
    require(isinstance(raw, dict) and set(raw) == {"partitiontable"}, "invalid_gpt")
    table = raw["partitiontable"]
    require(isinstance(table, dict) and table.get("label") == "gpt"
            and table.get("device") == device and table.get("unit") == "sectors"
            and table.get("sectorsize", 512) == 512, "unsupported_gpt")
    first, last = table.get("firstlba"), table.get("lastlba")
    require(type(first) is int and type(last) is int
            and 34 <= first <= last < length // 512 - 1, "invalid_gpt_bounds")
    entries = table.get("partitions")
    require(isinstance(entries, list) and 2 <= len(entries) <= 3, "unsupported_partitions")
    parts, numbers, guids, extents = [], set(), set(), []
    for part in entries:
        require(isinstance(part, dict)
                and set(part) <= {"node", "start", "size", "type", "uuid", "name", "attrs"},
                "unsupported_partition_metadata")
        match = re.fullmatch(re.escape(device) + r"p([1-9][0-9]{0,2})", part.get("node", ""))
        require(match is not None, "invalid_partition_node")
        number, start, size = int(match.group(1)), part.get("start"), part.get("size")
        require(number <= 128 and number not in numbers and type(start) is int
                and type(size) is int and size > 0 and first <= start <= last
                and start + size - 1 <= last, "invalid_partition_bounds")
        kind, guid = identifier(part.get("type")), identifier(part.get("uuid"))
        require(kind in ROOT_TYPES | {EFI, BIOS} and guid not in guids, "unsupported_partition")
        name, attrs = part.get("name", ""), part.get("attrs", "")
        require(isinstance(name, str) and len(name) <= 36 and name.isascii()
                and all(32 <= ord(char) < 127 for char in name), "invalid_partition_name")
        require(isinstance(attrs, str) and len(attrs) <= 256
                and re.fullmatch(r"[A-Za-z0-9:, ]*", attrs) is not None, "invalid_partition_attributes")
        numbers.add(number)
        guids.add(guid)
        extents.append((start, start + size))
        parts.append({"number": number, "start": start, "size": size, "type": kind,
                      "uuid": guid, "name": name, "attrs": attrs})
    extents.sort()
    require(all(a[1] <= b[0] for a, b in zip(extents, extents[1:])), "overlapping_partitions")
    require(sum(p["type"] in ROOT_TYPES for p in parts) == 1
            and sum(p["type"] == EFI for p in parts) == 1
            and sum(p["type"] == BIOS for p in parts) <= 1, "unsupported_partition_layout")
    require(all(p["size"] * 512 <= MAX_BIOS_BOOT_BYTES for p in parts if p["type"] == BIOS),
            "unsupported_bios_boot_partition")
    disk_guid = identifier(table.get("id"))
    require(disk_guid not in guids, "duplicate_disk_identifier")
    return {"id": disk_guid, "first": first, "last": last,
            "parts": sorted(parts, key=lambda part: part["number"])}


def table_input(table, device, length):
    lines = ["label: gpt", "label-id: " + table["id"], "unit: sectors",
             "first-lba: " + str(table["first"]), "last-lba: " + str(length // 512 - 34),
             "sector-size: 512"]
    for part in table["parts"]:
        fields = ["start=" + str(part["start"]), "size=" + str(part["size"]),
                  "type=" + part["type"], "uuid=" + part["uuid"]]
        if part["name"]:
            fields.append("name=" + json.dumps(part["name"]))
        if part["attrs"]:
            fields.append("attrs=" + json.dumps(part["attrs"]))
        lines.append(device + "p" + str(part["number"]) + " : " + ", ".join(fields))
    return ("\n".join(lines) + "\n").encode("ascii")


def attributes(device):
    raw = command(["/usr/sbin/blkid", "--probe", "--output", "export", device])
    result = {}
    for line in raw.decode("ascii", "strict").splitlines():
        key, separator, value = line.partition("=")
        require(separator and key not in result, "invalid_filesystem_attributes")
        result[key] = value
    return result


def fresh_uuid(used):
    result = str(uuid.uuid4())
    while result in used:
        result = str(uuid.uuid4())
    used.add(result)
    return result


def wait_partition(path):
    for _ in range(100):
        if os.path.exists(path) and stat.S_ISBLK(os.stat(path).st_mode):
            return
        time.sleep(0.05)
    raise Refused("partition_node_unavailable")


def zero(fd, size):
    block = bytes(1024 * 1024)
    os.lseek(fd, 0, os.SEEK_SET)
    written = 0
    while written < size:
        written += os.write(fd, block[:min(len(block), size - written)])
    os.fsync(fd)


def cleared(fd, size):
    os.lseek(fd, 0, os.SEEK_SET)
    remaining = size
    while remaining:
        data = os.read(fd, min(1024 * 1024, remaining))
        if not data or data.count(0) != len(data):
            return False
        remaining -= len(data)
    return True


def clear_bios_boot(device, size):
    """GRUB's BIOS core image lives here with the base root UUID; accounts boot through UEFI only."""
    fd = os.open(device, os.O_RDWR | os.O_EXCL | os.O_CLOEXEC)
    try:
        info = os.fstat(fd)
        require(stat.S_ISBLK(info.st_mode) and os.lseek(fd, 0, os.SEEK_END) == size,
                "invalid_bios_boot_partition")
        zero(fd, size)
        require(cleared(fd, size), "bios_boot_clear_failed")
    finally:
        os.close(fd)


def new_disk_info(fd):
    info = os.fstat(fd)
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
            and 4 * 1024**2 <= info.st_size <= MAX_DISK_BYTES
            and info.st_size % 512 == 0, "invalid_new_disk")
    return info


def run(path):
    global FAILED_TOOL
    require(os.geteuid() == 0, "root_required")
    require(all(shutil.which(tool, path=ENV["PATH"]) is not None for tool in TOOLS),
            "filesystem_tools_unavailable")
    require(path.is_absolute() and path.name == "disk.img"
            and path.parent.name == "disk-identity", "invalid_disk_path")
    libc = ctypes.CDLL(None, use_errno=True)
    require(libc.unshare(0x00020000) == 0, "private_mount_namespace_unavailable")
    command(["/usr/bin/mount", "--make-rprivate", "/"])
    fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
    loops, mounts, work, complete = [], [], None, False
    try:
        info = new_disk_info(fd)
        loop = command(["/usr/sbin/losetup", "--find", "--show", "--partscan",
                        "/proc/self/fd/" + str(fd)], pass_fds=(fd,)).decode("ascii").strip()
        require(re.fullmatch(r"/dev/loop[0-9]+", loop) is not None, "invalid_loop_device")
        loops.append(loop)
        require(command(["/usr/sbin/blockdev", "--getro", loop]).strip() == b"0", "read_only_disk")
        command(["/usr/sbin/sfdisk", "--verify", loop])
        original = partition_table(json.loads(command(["/usr/sbin/sfdisk", "--json", loop])),
                                   loop, info.st_size)
        table = json.loads(json.dumps(original))
        root = next(part for part in table["parts"] if part["type"] in ROOT_TYPES)
        efi = next(part for part in table["parts"] if part["type"] == EFI)
        bios = next((part for part in table["parts"] if part["type"] == BIOS), None)
        root_device, efi_device = [loop + "p" + str(part["number"]) for part in [root, efi]]
        bios_device = bios and loop + "p" + str(bios["number"])
        for device in [root_device, efi_device]:
            wait_partition(device)
        root_attrs, efi_attrs = attributes(root_device), attributes(efi_device)
        require(root_attrs.get("TYPE") == "ext4" and efi_attrs.get("TYPE") == "vfat",
                "unsupported_filesystems")
        old_root, old_efi = identifier(root_attrs.get("UUID")), fat_identifier(efi_attrs.get("UUID"))
        used = {original["id"]} | {part["uuid"] for part in original["parts"]}
        require(old_root not in used, "ambiguous_filesystem_identifier")
        used.add(old_root)
        table["id"] = fresh_uuid(used)
        replacements = {original["id"]: table["id"]}
        for part in table["parts"]:
            replacements[part["uuid"]] = fresh_uuid(used)
            part["uuid"] = replacements[part["uuid"]]
        new_root = fresh_uuid(used)
        new_efi = uuid.uuid4().hex[:8].upper()
        while new_efi in {"00000000", "12345678", old_efi.replace("-", "")}:
            new_efi = uuid.uuid4().hex[:8].upper()
        replacements.update({old_root: new_root, old_efi.lower(): new_efi[:4] + "-" + new_efi[4:]})
        command(["/usr/sbin/e2fsck", "-f", "-n", root_device])
        command(["/usr/sbin/fsck.vfat", "-n", efi_device])
        work = Path(tempfile.mkdtemp(prefix="cm-disk-identity-", dir="/run"))
        mount_root = work / "root"
        mount_root.mkdir(mode=0o700)
        for writable in [False, True]:
            options = ("rw" if writable else "ro,noload") + ",nodev,nosuid,noexec"
            command(["/usr/bin/mount", "-t", "ext4", "-o", options, root_device, str(mount_root)])
            mounts.append(mount_root)
            efi_mount = safe_directory(mount_root, "boot/efi")
            command(["/usr/bin/mount", "-t", "vfat", "-o",
                     ("rw" if writable else "ro") + ",nodev,nosuid,noexec", efi_device, str(efi_mount)])
            mounts.append(efi_mount)
            if writable:
                apply_references(mount_root, changes, replacements, new_root, command=command)
                remove_bios_core(mount_root, bios is not None)
                remaining, _ = replacement_plan(mount_root, replacements)
                require(not remaining, "stale_boot_references")
                command(["/usr/bin/sync", "--file-system", str(mount_root)])
                command(["/usr/bin/sync", "--file-system", str(efi_mount)])
            else:
                changes, reference_count = replacement_plan(mount_root, replacements, allow_rebuild=True)
                bios_core(mount_root, bios is not None)
            for mounted in [efi_mount, mount_root]:
                command(["/usr/bin/umount", str(mounted)])
                mounts.remove(mounted)
            if not writable:
                command(["/usr/sbin/sfdisk", "--no-reread", "--no-tell-kernel", loop],
                        data=table_input(table, loop, info.st_size))
                command(["/usr/sbin/blockdev", "--rereadpt", loop])
                for device in [root_device, efi_device]:
                    wait_partition(device)
                command(["/usr/sbin/tune2fs", "-U", new_root, root_device])
                command(["/usr/sbin/fatlabel", "--volume-id", efi_device, new_efi])
                if bios:
                    wait_partition(bios_device)
                    clear_bios_boot(bios_device, bios["size"] * 512)
        command(["/usr/sbin/e2fsck", "-f", "-n", root_device])
        command(["/usr/sbin/fsck.vfat", "-n", efi_device])
        command(["/usr/sbin/sfdisk", "--verify", loop])
        actual = partition_table(json.loads(command(["/usr/sbin/sfdisk", "--json", loop])),
                                 loop, info.st_size)
        require(actual["id"] == table["id"] and actual["parts"] == table["parts"],
                "partition_identity_write_failed")
        require(attributes(root_device).get("UUID") == new_root
                and fat_identifier(attributes(efi_device).get("UUID")) == new_efi[:4] + "-" + new_efi[4:],
                "filesystem_identity_write_failed")
        if bios:
            check = os.open(bios_device, os.O_RDONLY | os.O_CLOEXEC)
            try:
                require(cleared(check, bios["size"] * 512), "bios_boot_clear_failed")
            finally:
                os.close(check)
        command(["/usr/sbin/blockdev", "--flushbufs", loop])
        command(["/usr/sbin/losetup", "--detach", loop])
        loops.clear()
        os.fsync(fd)
        complete = True
        return {"schema": 1, "complete": True, "rootUuid": new_root,
                "efiUuid": new_efi[:4] + "-" + new_efi[4:], "diskGuid": table["id"],
                "previousRootUuid": old_root, "previousEfiUuid": old_efi,
                "previousDiskGuid": original["id"], "bootReferencesUpdated": reference_count,
                "partitions": [{"number": before["number"], "previousGuid": before["uuid"],
                                "guid": after["uuid"]}
                               for before, after in zip(original["parts"], table["parts"])]}
    except Exception:
        FAILED_TOOL = LAST_TOOL
        raise
    finally:
        cleanup_ok = True
        for mounted in reversed(mounts):
            try:
                command(["/usr/bin/umount", str(mounted)], timeout=30)
            except (Refused, OSError, subprocess.SubprocessError):
                cleanup_ok = False
        for loop in reversed(loops):
            try:
                command(["/usr/sbin/losetup", "--detach", loop], timeout=30)
            except (Refused, OSError, subprocess.SubprocessError):
                cleanup_ok = False
        if work is not None and cleanup_ok:
            shutil.rmtree(work)
        os.close(fd)
        if complete:
            require(cleanup_ok, "cleanup_failed")


def main():
    try:
        require(len(sys.argv) == 2, "invalid_arguments")
        result = run(Path(sys.argv[1]))
    except Refused as error:
        result = {"schema": 1, "complete": False, "error": str(error)}
    except Exception:
        result = {"schema": 1, "complete": False, "error": "disk_identity_failed"}
    if not result["complete"] and result["error"] == "filesystem_tool_failed" and FAILED_TOOL in TOOLS:
        result["tool"] = FAILED_TOOL
    sys.stdout.write(json.dumps(result, separators=(",", ":")) + "\n")
    return 0 if result["complete"] else 1


if __name__ == "__main__":
    sys.exit(main())
