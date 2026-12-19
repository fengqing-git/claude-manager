#!/usr/bin/env python3
"""Windows update patches (docs/release.md 〈增量更新〉): a release's files from its setup program, and
the setup program of a patch, which updates an installation of an older release in place.

  patch_package.py unpack <setup.exe> <new folder> --version V
  patch_package.py build --new <folder> --from A --to B --patch <.cmpatch> --tool <cm-patch.exe> --output <exe>
  patch_package.py prune <folder>
  patch_package.py last

`unpack` extracts with 7-Zip and keeps exactly the signed inventory's files, each checked by size and
SHA-256 against the inventory, whose signature is checked first. `build` makes the patch's setup
program from scripts/windows/installer.nsi in its patch mode, with the new release's runtime service as
the setup helper, and checks that the program carries exactly the files it was given. `prune` removes
the folders a swap emptied, as the setup program does next. `last` prints the control files a swap moves
in after all others (cm-patch swap --last).
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package  # noqa: E402

ROOT = package.ROOT
INSTALLER = ROOT / "scripts/windows/installer.nsi"
PUBLIC_KEY = ROOT / "scripts/windows/release-public-key.bin"
INVENTORY = "runtime-release.json"
SIGNATURE = "runtime-release.sig"
# What the setup program unpacks for itself, and the uninstaller it writes; neither is a release file.
SETUP_ONLY = ("$PLUGINSDIR", "Uninstall.exe")
CONTROL_SUFFIX = ".cm-new"
# The last release whose files may have one of package.RETIRED_ROLES.
RETIRED_ROLES_UNTIL = (0, 1, 62)
# Inside a patch's setup program ($PLUGINSDIR), by the names installer.nsi gives them.
CARRIED = {"patch": "update.cmpatch", "tool": "cm-patch.exe", "helper": "cm-setup-helper.exe"}
SEVEN_ZIP = os.environ.get("CM_SEVEN_ZIP", "7zz")
OPENSSL = os.environ.get("CM_RELEASE_OPENSSL", "/opt/homebrew/opt/openssl@3/bin/openssl")


def fail(message):
    raise SystemExit(f"patch_package.py: {message}")


def digest(path):
    return package.digest(path)


def extract(archive, folder, *names):
    """7-Zip's reading of a setup program into the empty `folder`: everything, or only `names`."""
    command = [SEVEN_ZIP, "x", "-y", "-bso0", "-bsp0", f"-o{folder}", "--", str(archive), *names]
    subprocess.run(command, check=True)


def verify_signature(inventory, signature, public_key=PUBLIC_KEY):
    """The inventory is signed by the Windows release key the runtime service trusts."""
    with tempfile.TemporaryDirectory() as work:
        der = Path(work) / "release-public.der"
        der.write_bytes(bytes.fromhex("302a300506032b6570032100") + public_key.read_bytes())
        result = subprocess.run([OPENSSL, "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                                 "-inkey", str(der), "-in", str(inventory), "-sigfile", str(signature)],
                                capture_output=True)
    if result.returncode != 0:
        fail(f"{inventory} is not signed by the Windows release key")


def roles(version):
    """What the inventory of release `version` may call its files."""
    if tuple(map(int, version.split("."))) <= RETIRED_ROLES_UNTIL:
        return package.ROLES | package.RETIRED_ROLES
    return package.ROLES


def verify(tree, version, public_key=PUBLIC_KEY):
    """`tree` holds exactly the files of release `version`'s signed inventory, byte for byte; returns the
    inventory."""
    inventory, signature = tree / INVENTORY, tree / SIGNATURE
    for path in (inventory, signature):
        if path.is_symlink() or not path.is_file():
            fail(f"{tree} has no {path.name}")
    verify_signature(inventory, signature, public_key)
    manifest = json.loads(inventory.read_bytes())
    package.validate_manifest(manifest, roles(version))
    if manifest["build_id"] != f"cm-windows-{version}":
        fail(f"{tree} holds build {manifest['build_id']!r}, not release {version}")
    expected = sorted((member["path"], member["size"], member["sha256"]) for member in manifest["files"])
    found = sorted((member["path"], member["size"], member["sha256"]) for member in package.inventory(tree))
    if found != expected:
        missing = sorted({entry[0] for entry in expected} - {entry[0] for entry in found})
        extra = sorted({entry[0] for entry in found} - {entry[0] for entry in expected})
        differ = sorted({entry[0] for entry in set(found) ^ set(expected)} - set(missing) - set(extra))
        fail(f"{tree} differs from its inventory: missing {missing[:5]}, extra {extra[:5]}, "
             f"different {differ[:5]}")
    return manifest


def normalize(tree):
    """Plain permissions, so a patch made from two unpacked releases records no mode changes."""
    for path in [tree, *tree.rglob("*")]:
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            path.chmod(0o755)
        elif stat.S_ISREG(mode):
            path.chmod(0o644)


def unpack(setup, folder, version, public_key=PUBLIC_KEY):
    if folder.exists() and any(folder.iterdir()):
        fail(f"{folder} is not empty")
    folder.mkdir(parents=True, exist_ok=True)
    raw = Path(tempfile.mkdtemp(prefix=".unpack.", dir=folder.parent))
    try:
        extract(setup, raw)
        for path in sorted(raw.rglob("*")):
            info = path.lstat()
            if stat.S_ISLNK(info.st_mode) or not (stat.S_ISREG(info.st_mode) or stat.S_ISDIR(info.st_mode)):
                fail(f"{setup} holds {path.relative_to(raw)}, which is not a file or folder")
        for entry in sorted(raw.iterdir()):
            if entry.name in SETUP_ONLY:
                continue
            name = entry.name
            if name.endswith(CONTROL_SUFFIX) and name[:-len(CONTROL_SUFFIX)] in package.CONTROL_FILES:
                name = name[:-len(CONTROL_SUFFIX)]
            if (folder / name).exists():
                fail(f"{setup} holds {name} twice")
            os.rename(entry, folder / name)
    finally:
        shutil.rmtree(raw, ignore_errors=True)
    normalize(folder)
    manifest = verify(folder, version, public_key)
    print(json.dumps({"folder": str(folder), "version": version, "files": len(manifest["files"]) + 2}))


def prune(tree):
    """What --prune-install does about the folders a swap emptied; a file left in one keeps it."""
    for name in package.RELEASE_FOLDERS:
        for folder, _, _ in os.walk(tree / name, topdown=False):
            if not os.listdir(folder):
                os.rmdir(folder)


def control_last(manifest):
    """The control files, in the order the full setup program swaps them: the patch's setup program
    moves them in after every other file."""
    paths = {member["path"] for member in manifest["files"]} | {INVENTORY, SIGNATURE}
    controlled = {member["path"] for member in manifest["files"] if member["role"] in {"client", "service"}}
    if not controlled <= set(package.CONTROL_FILES) or not set(package.CONTROL_FILES) <= paths:
        fail("the control files differ from the inventory's client and service files")
    return ",".join(package.CONTROL_FILES)


def check_carried(output, sources):
    """The setup program holds the patch, the tool and the helper exactly as given."""
    with tempfile.TemporaryDirectory(dir=output.parent) as work:
        names = [f"$PLUGINSDIR/{CARRIED[key]}" for key in sources]
        extract(output, work, *names)
        for key, name in CARRIED.items():
            if key not in sources:
                continue
            carried = Path(work) / "$PLUGINSDIR" / name
            if not carried.is_file() or digest(carried) != digest(sources[key]):
                fail(f"{output.name} does not carry {sources[key]} as {name}")


def build(new, source, target, patch, tool, output, public_key=PUBLIC_KEY, test_root=None):
    """`test_root` (a Windows folder) makes a test build that patches only that folder."""
    if test_root is not None and ("test" not in output.name.lower() or '"' in test_root or not test_root):
        fail("a test build needs a quote-free folder and an output name saying test")
    manifest = verify(new, target, public_key)
    package.pe(tool)
    helper = new / "cm-runtime-service.exe"
    package.pe(helper)
    if not patch.is_file() or patch.stat().st_size == 0:
        fail(f"no patch at {patch}")
    last = control_last(manifest)
    output = output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    work = output.parent / f"nsis-patch-{source}"
    work.mkdir(exist_ok=True)
    paths = [member["path"] for member in manifest["files"]] + [INVENTORY, SIGNATURE]
    (work / "remove.nsh").write_text(package.removal_include(paths))
    partial = output.with_name(output.name + ".part")
    partial.unlink(missing_ok=True)
    command = ["makensis", "-V2", "-DOUTPUT=" + str(partial), "-DAPP_VERSION=" + target,
               "-DPATCH_FROM=" + source, "-DPATCH_FILE=" + str(patch.resolve()),
               "-DPATCH_TOOL=" + str(tool.resolve()), "-DPATCH_LAST=" + last,
               "-DREMOVE_PAYLOAD=" + str(work / "remove.nsh"),
               "-DICON=" + str(ROOT / "apps/desktop/src-tauri/icons/icon.ico"),
               "-DBOOTSTRAP=" + str(helper),
               *(["-DPATCH_TEST_ROOT=" + test_root] if test_root is not None else []), str(INSTALLER)]
    # makensis aborts with std::bad_alloc under the C locale.
    subprocess.run(command, check=True, env={**os.environ, "LC_ALL": "en_US.UTF-8"})
    carried = {"patch": patch, "tool": tool}
    if test_root is None:
        carried["helper"] = helper
    check_carried(partial, carried)
    os.replace(partial, output)
    print(json.dumps({"installer": str(output), "sha256": digest(output), "size": output.stat().st_size}))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    unpacking = commands.add_parser("unpack")
    unpacking.add_argument("setup", type=Path)
    unpacking.add_argument("folder", type=Path)
    unpacking.add_argument("--version", required=True)
    building = commands.add_parser("build")
    building.add_argument("--new", type=Path, required=True)
    building.add_argument("--from", dest="source", required=True)
    building.add_argument("--to", dest="target", required=True)
    building.add_argument("--patch", type=Path, required=True)
    building.add_argument("--tool", type=Path, required=True)
    building.add_argument("--output", type=Path, required=True)
    building.add_argument("--test-root", help="Test PCs only: patch this folder, nothing else")
    pruning = commands.add_parser("prune")
    pruning.add_argument("folder", type=Path)
    commands.add_parser("last")
    args = parser.parse_args()
    if args.command == "last":
        print(",".join(package.CONTROL_FILES))
    elif args.command == "prune":
        prune(args.folder)
    elif args.command == "unpack":
        unpack(args.setup, args.folder, args.version)
    else:
        build(args.new.resolve(), args.source, args.target, args.patch, args.tool, args.output,
              test_root=args.test_root)


if __name__ == "__main__":
    main()
