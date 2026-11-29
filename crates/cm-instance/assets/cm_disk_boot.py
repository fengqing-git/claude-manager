"""Validate and update the generated GRUB configuration of an offline new disk."""

import os
from pathlib import Path
import re
import stat
import struct
import tempfile
import uuid


class Refused(Exception):
    pass


def require(condition, reason):
    if not condition:
        raise Refused(reason)


def safe_directory(root, relative):
    path = root
    parts = Path(relative).parts
    require(parts and all(part not in {".", "..", "/"} for part in parts), "invalid_boot_path")
    for part in parts:
        path /= part
        info = path.lstat()
        require(stat.S_ISDIR(info.st_mode) and not stat.S_ISLNK(info.st_mode), "invalid_boot_directory")
    return path


def safe_file(root, relative, *, required=False):
    path = root
    parts = Path(relative).parts
    require(parts and all(part not in {".", "..", "/"} for part in parts), "invalid_boot_path")
    for index, part in enumerate(parts):
        path /= part
        try:
            info = path.lstat()
        except FileNotFoundError:
            require(not required, "missing_boot_configuration")
            return None
        require(not stat.S_ISLNK(info.st_mode), "linked_boot_configuration")
        if index + 1 != len(parts):
            require(stat.S_ISDIR(info.st_mode), "invalid_boot_directory")
        else:
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
                    and info.st_size <= 16 * 1024 * 1024, "invalid_boot_configuration")
    return path


def boot_files(root):
    result = [safe_file(root, "etc/fstab", required=True),
              safe_file(root, "boot/grub/grub.cfg", required=True)]
    for name in ["etc/default/grub", "etc/initramfs-tools/conf.d/resume"]:
        path = safe_file(root, name)
        if path is not None:
            result.append(path)
    for name in ["boot/grub", "boot/efi/EFI"]:
        folder = safe_directory(root, name)
        count = 0
        for directory, subdirs, files in os.walk(folder, followlinks=False):
            for child in subdirs + files:
                count += 1
                require(count <= 4096, "boot_file_limit")
                candidate = Path(directory) / child
                require(not candidate.is_symlink(), "linked_boot_configuration")
                if candidate.is_file() and (candidate.suffix.lower() in {".cfg", ".efi"}
                                            or candidate.name == "grubenv"):
                    path = safe_file(root, candidate.relative_to(root))
                    if path not in result:
                        result.append(path)
    require(any(path.suffix.lower() == ".efi" for path in result), "missing_efi_bootloader")
    return result


BIOS_CORE = "boot/grub/i386-pc/core.img"


def bios_core(root, has_bios_partition):
    """GRUB's BIOS core image, which embeds the base root UUID; None on layouts without one."""
    path = safe_file(root, BIOS_CORE)
    require(path is None or has_bios_partition, "unsupported_bios_boot_layout")
    return path


def remove_bios_core(root, has_bios_partition):
    """Accounts boot through UEFI only, so the BIOS core image is removed rather than rebuilt."""
    path = bios_core(root, has_bios_partition)
    if path is not None:
        os.unlink(path)
        fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
    require(not os.path.lexists(root / BIOS_CORE), "bios_core_removal_failed")


def unsigned_efi(data):
    require(len(data) >= 64 and data[:2] == b"MZ", "invalid_efi_image")
    offset = struct.unpack_from("<I", data, 60)[0]
    require(offset <= len(data) - 24 and data[offset:offset + 4] == b"PE\0\0", "invalid_efi_image")
    machine, optional_size = struct.unpack_from("<H", data, offset + 4)[0], struct.unpack_from("<H", data, offset + 20)[0]
    optional = offset + 24
    require(machine in {0xaa64, 0x8664} and optional_size >= 152
            and optional + optional_size <= len(data)
            and struct.unpack_from("<H", data, optional)[0] == 0x20b, "unsupported_efi_image")
    certificates = struct.unpack_from("<II", data, optional + 144)
    require(certificates == (0, 0), "signed_boot_identifier")
    return "arm64-efi" if machine == 0xaa64 else "x86_64-efi"


def replacement_plan(root, replacements, *, allow_rebuild=False):
    changes = []
    count = 0
    pattern = re.compile(b"|".join(re.escape(key.encode("ascii")) for key in replacements), re.I)
    for path in boot_files(root):
        original = path.read_bytes()
        if path.suffix.lower() == ".efi" or path.name == "grubenv":
            lower = original.lower()
            if any(old.encode("ascii") in lower or old.encode("utf-16le") in lower for old in replacements):
                require(allow_rebuild, "embedded_boot_identifier")
                if path.suffix.lower() == ".efi":
                    # grub-install leaves an unsigned grub.efi next to core.efi; neither is booted.
                    allowed = {
                        "boot/grub/arm64-efi/core.efi", "boot/grub/x86_64-efi/core.efi",
                        "boot/grub/arm64-efi/grub.efi", "boot/grub/x86_64-efi/grub.efi",
                        "boot/efi/efi/boot/bootaa64.efi", "boot/efi/efi/boot/bootx64.efi",
                        "boot/efi/efi/debian/grubaa64.efi", "boot/efi/efi/debian/grubx64.efi",
                    }
                    require(path.relative_to(root).as_posix().lower() in allowed,
                            "unknown_embedded_bootloader")
                    unsigned_efi(original)
                changes.append((path.relative_to(root), original, None))
                count += 1
            continue
        original.decode("utf-8", "strict")
        changed, current = pattern.subn(lambda match: replacements[match[0].decode("ascii").lower()]
                                       .encode("ascii"), original)
        if current:
            changes.append((path.relative_to(root), original, changed))
            count += current
    require(count <= 4096, "boot_reference_limit")
    return changes, count


def generated_bootloader(original, new_root, command):
    platform = unsigned_efi(original)
    with tempfile.TemporaryDirectory(prefix="cm-grub-identity-", dir="/run") as temporary:
        folder = Path(temporary)
        config, output = folder / "load.cfg", folder / "core.efi"
        config.write_text("search.fs_uuid " + str(uuid.UUID(new_root)) + " root\nset prefix=($root)'/boot/grub'\n")
        command(["/usr/bin/grub-mkimage", "-O", platform, "-p", "/boot/grub", "-c", str(config),
                 "-o", str(output), "part_gpt", "ext2", "search_fs_uuid", "normal", "configfile", "linux", "gzio"])
        result = output.read_bytes()
        require(len(result) <= 16 * 1024 * 1024 and unsigned_efi(result) == platform,
                "invalid_generated_bootloader")
        return result


def update_environment(path, replacements, command):
    raw = command(["/usr/bin/grub-editenv", str(path), "list"]).decode("ascii", "strict")
    entries = raw.splitlines()
    require(len(entries) <= 64, "invalid_grub_environment")
    for entry in entries:
        key, separator, value = entry.partition("=")
        require(separator and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,63}", key) is not None
                and len(value) <= 4096 and all(32 <= ord(char) < 127 for char in value), "invalid_grub_environment")
        changed = value
        for old, new in replacements.items():
            changed = re.sub(re.escape(old), new, changed, flags=re.I)
        if changed != value:
            command(["/usr/bin/grub-editenv", str(path), "set", key + "=" + changed])


def apply_references(root, changes, replacements=None, new_root=None, *, command=None):
    for relative, original, changed in changes:
        path = safe_file(root, relative, required=True)
        if changed is None and path.name == "grubenv":
            require(path.read_bytes() == original and replacements is not None and command is not None,
                    "boot_configuration_changed")
            update_environment(path, replacements, command)
            continue
        if changed is None:
            require(new_root is not None and command is not None, "missing_boot_identifier")
            changed = generated_bootloader(original, new_root, command)
        fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC)
        with os.fdopen(fd, "r+b") as output:
            info = os.fstat(output.fileno())
            require(info.st_nlink == 1 and output.read() == original, "boot_configuration_changed")
            output.seek(0)
            output.write(changed)
            output.truncate()
            output.flush()
            os.fsync(output.fileno())
        require(path.read_bytes() == changed, "boot_configuration_write_failed")


