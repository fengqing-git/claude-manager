"""Runs as root inside Linux: the export copier's journal replay and its reading of the files
against small ext4 images that were closed cleanly, left mounted, left mounted with damage, with
recorded errors, with stored mount options or a journal elsewhere, short of room for the replay,
or with a directory that can't be read. argv[1] is the copier, base64. Prints one JSON line."""

import base64
import hashlib
import importlib.util
import json
import os
import socket
from pathlib import Path
import subprocess
import sys
import tempfile

WORK = Path(tempfile.mkdtemp(prefix="cm-export-faults-", dir="/var/tmp"))


def sh(*arguments):
    return subprocess.run(arguments, check=True, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL).stdout.decode()


def load_copier():
    path = WORK / "copier.py"
    path.write_bytes(base64.b64decode(sys.argv[1]))
    spec = importlib.util.spec_from_file_location("copier", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def image(name, *, left_mounted=True, damaged=False, errors=False, unreadable=False, superblock=None,
          socket_left=False):
    """A file system whose `a/victim` predates the last mount and whose `b/late` was written in
    it, next to a deleted file still held open. `superblock` is a debugfs `ssv` applied to the
    image left mounted."""
    raw, point = WORK / (name + ".img"), WORK / (name + ".mnt")
    point.mkdir()
    sh("truncate", "-s", "256M", str(raw))
    sh("mkfs.ext4", "-q", "-F", "-O", "orphan_file", "-E", "lazy_itable_init=0,lazy_journal_init=0", str(raw))
    sh("mount", "-o", "loop", str(raw), str(point))
    (point / "a").mkdir()
    (point / "a" / "victim").write_text("victim")
    for index in range(64):
        (point / ("pad%d" % index)).write_text("pad")
    (point / "b").mkdir()
    (point / "b" / "marker").write_text("marker")
    sh("umount", str(point))
    if damaged:
        # Cleared outside the journal, so no replay brings it back.
        sh("debugfs", "-w", "-R", "clri /a/victim", str(raw))
    if unreadable:
        block_size = int(sh("dumpe2fs", "-h", str(raw)).split("Block size:")[1].split()[0])
        block = int(sh("debugfs", "-R", "blocks /a", str(raw)).split()[0])
        with open(raw, "r+b") as disk:
            disk.seek(block * block_size + 40)
            disk.write(b"XXXXXXXX")
    if not left_mounted:
        return raw
    loop = sh("losetup", "--find", "--show", str(raw)).strip()
    sh("mount", loop, str(point))
    held = open(point / "b" / "held", "w")
    held.write("x" * 65536)
    held.flush()
    os.unlink(point / "b" / "held")
    (point / "b" / "late").write_text("late")
    listener = None
    if socket_left:
        # A server's socket file, as a forced stop leaves it.
        listener = socket.socket(socket.AF_UNIX)
        listener.bind(str(point / "b" / "hub.sock"))
    if errors:
        Path("/sys/fs/ext4/%s/trigger_fs_error" % Path(loop).name).write_text("cm export test")
    os.sync()
    left = WORK / (name + ".left")
    sh("cp", "--sparse=always", str(raw), str(left))
    held.close()
    if listener is not None:
        listener.close()
    sh("umount", str(point))
    sh("losetup", "--detach", loop)
    if superblock:
        sh("debugfs", "-w", "-R", "ssv " + superblock, str(left))
    return left


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def small_store(name, size):
    """A tmpfs of `size` to hold a replay's changes instead of /var/tmp."""
    point = WORK / ("store-" + name)
    point.mkdir(mode=0o700)
    sh("mount", "-t", "tmpfs", "-o", "size=%s,mode=0700" % size, "tmpfs", str(point))
    return point


def fill(path):
    with open(path / "filler", "wb") as filler:
        try:
            while True:
                filler.write(b"\0" * (1 << 20))
                filler.flush()
        except OSError:
            pass


def outcome(copier, path, *, check=True, store=None, fill_store=False):
    """What the copy makes of `path`, as its run would: the files it reads, or the refusal.
    `store` stands in for the replay's store; `fill_store` fills it once the view exists."""
    before = digest(path)
    loop = sh("losetup", "--find", "--show", "--read-only", str(path)).strip()
    loops, mounts, overlays = [loop], [], []
    mounted = WORK / ("view-" + path.name)
    mounted.mkdir()
    original_store, original_wait = copier.REPLAY_STORE, copier.wait_partition
    if store is not None:
        copier.REPLAY_STORE = store
    if fill_store:
        def wait_then_fill(node):
            original_wait(node)
            if node.startswith("/dev/mapper/"):
                fill(store)
        copier.wait_partition = wait_then_fill
    result = {}
    try:
        device, replayed = copier.replayed(loop, path.stat().st_size // 512, mounts, overlays, check)
        copier.ext4_settings(copier.command(["/usr/sbin/dumpe2fs", "-h", device]), path.stat().st_size)
        copier.command(["/usr/bin/mount", "-t", "ext4", "-o", "ro,noload,nodev,nosuid,noexec,errors=remount-ro",
                        device, str(mounted)])
        mounts.append(mounted)
        listing = WORK / ("list-" + path.name)
        copier.file_list(mounted, listing, "/home/nobody")
        listed = listing.read_bytes().split(b"\0")
        result = {"replayed": replayed, "socketListed": any(name.endswith(b".sock") for name in listed),
                  "files": sorted(
            str(entry.relative_to(mounted)) for entry in mounted.rglob("*")
            if entry.name != "lost+found" and not entry.name.startswith("pad"))}
    except copier.Refused as error:
        result = {"refused": str(error), "views": len(overlays)}
        if error.tool:
            result["tool"] = error.tool
    finally:
        copier.REPLAY_STORE, copier.wait_partition = original_store, original_wait
    result["cleanedUp"] = copier.unwind(mounts, overlays, loops)
    result["sourceUnchanged"] = digest(path) == before
    mounted.rmdir()
    if store is not None:
        sh("umount", str(store))
    return result


def main():
    copier = load_copier()
    results = {
        "clean": outcome(copier, image("clean", left_mounted=False)),
        "leftMounted": outcome(copier, image("left")),
        "leftMountedDamaged": outcome(copier, image("damaged", damaged=True)),
        "leftMountedDamagedUnchecked": outcome(copier, WORK / "damaged.left", check=False),
        "leftMountedWithErrors": outcome(copier, image("errors", errors=True)),
        "leftMountedWithMountOptions": outcome(copier, image("options", superblock="mount_opts nodelalloc")),
        "leftMountedWithOutsideJournal": outcome(copier, image("journal", superblock="journal_dev 0x0801")),
        "leftMountedNoRoomBefore": outcome(copier, WORK / "left.left", store=small_store("before", "16M")),
        "leftMountedNoRoomDuring": outcome(copier, WORK / "left.left", store=small_store("during", "100M"),
                                           fill_store=True),
        "unreadableDirectory": outcome(copier, image("unreadable", left_mounted=False, unreadable=True)),
        "leftMountedWithSocket": outcome(copier, image("socket", socket_left=True)),
    }
    results["noDeviceLeft"] = "cm-archive-" not in sh("dmsetup", "ls")
    results["noStoreLeft"] = not any(Path("/var/tmp").glob("cm-archive-replay-*"))
    print(json.dumps(results, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    finally:
        for mount in sorted(WORK.glob("store-*"), reverse=True):
            subprocess.run(["umount", str(mount)], check=False, stderr=subprocess.DEVNULL)
        subprocess.run(["rm", "-rf", "--one-file-system", str(WORK)], check=False)
