#!/usr/bin/env python3
"""Sign a complete Windows runtime inventory and build its administrator installer."""
import argparse
import hashlib
import importlib.util
import json
import os
import re
import stat
from pathlib import Path
import shutil
import struct
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]


def app_version():
    """The app's version, from the workspace manifest that every crate inherits."""
    text = (ROOT / "Cargo.toml").read_text()
    match = re.search(r'^\[workspace\.package\][^\[]*?^version = "([0-9]+\.[0-9]+\.[0-9]+)"$', text, re.M | re.S)
    if not match:
        raise ValueError("the workspace version is missing or is not MAJOR.MINOR.PATCH")
    return match.group(1)


SETUP_PACKAGES = "linux/setup-packages"
# Task Manager and every process list name each account's Linux by this program.
LINUX_QEMU = "linux/qemu/cm-sandbox.exe"
# The stock package's program, which the build replaces; it never ships.
STOCK_QEMU = "linux/qemu/qemu-system-x86_64.exe"
LINUX_ASSETS = "linux/assets.json"
# Claude Desktop's display program for the accounts' x86_64 Linux (docs/claude-desktop.md).
LINUX_DESKTOP = "linux/desktop/cm-desktop-display"
# The Linux end of the management channel (crates/cm-guest-bridge), assets.json's "helper".
LINUX_BRIDGE = "linux/cm-guest-bridge"
# The bridges earlier official releases shipped (assets.json's "previous_helpers"): only a seed
# holding one of them keeps booting it when the update cannot be written (docs/vm.md).
RELEASED_BRIDGES = ROOT / "scripts/windows/released-bridges.json"
# The Debian packages the bridge's bootstrap installs, as the reviewed stage carries them.
GUEST_PACKAGES = "linux/packages"
GUEST_PACKAGES_LOCK = ROOT / "scripts/windows/debian-guest-lock.json"
LINUX_FIRMWARE = "linux/qemu/share/edk2-x86_64-code.fd"
QEMU_LICENSE = "linux/qemu/COPYING"
ROLES = {"service", "client", "library", "linux_qemu", "linux_firmware", "browser", "data"}
BROWSER_PROGRAM = "browser/chrome.exe"
BROWSER_MANIFEST = "browser/cm-browser-manifest.json"
# What a production core declares with 1. The daemon runs a core without one of them, with that
# feature off, so an old core has to be stopped here.
BROWSER_FEATURES = ("network_ipc", "devtools_ipc", "local_services_gate", "profile_crypto", "profile_rekey",
                    "lan_access")
XRAY = "xray.exe"
XRAY_LICENSES = "xray-core/licenses"
XRAY_LICENSE_FILES = ("LICENSE", "SOURCE.txt", "THIRD-PARTY-NOTICES.txt")
XRAY_SCRIPT = ROOT / "scripts/xray/build.py"
XRAY_LOCK = ROOT / "scripts/xray/xray-lock.json"
# What makes an installation verifiable: the programs the service checks (roles client and service)
# and the signed inventory. The installer writes them last, beside the old ones, and swaps them in
# together, so an interrupted update leaves the previous release's set whole.
CONTROL_FILES = ("claude-manager.exe", "cm.exe", "cm-daemon.exe", "cm-runtime-service.exe",
                 "runtime-release.json", "runtime-release.sig")
# What Cargo builds that goes beside cm-daemon.exe as it is. cm-plugin, which the daemon runs to
# build plugins in developer mode, is plain data like cm-hostctl, and no sandbox may read it.
PROGRAMS = ("claude-manager", "cm", "cm-daemon", "cm-hostctl", "cm-plugin", "cm-runtime-service")
PLUGIN_HOST = "cm-plugin-host.exe"


def stage_plugin_host(stage, source):
    """The plugin host next to cm-daemon.exe, which starts it from there. Its AppContainers may
    read this one program and nothing else of the installation (install-acl.ps1
    Grant-PluginHostSandboxRead). Plain data to the service, like Xray-core."""
    if not source.is_file():
        raise ValueError(f"the plugin host was not built: {source}")
    pe(source)
    shutil.copy2(source, stage / PLUGIN_HOST)


def stage_setup_packages(stage):
    """The pinned Debian packages Linux's first-time setup installs, listed in assets.json."""
    spec = importlib.util.spec_from_file_location("cm_linux_packages", ROOT / "scripts/linux-packages/packages.py")
    packages = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(packages)
    lock = packages.stage("amd64", ROOT / "target/linux-packages/amd64", stage / SETUP_PACKAGES)
    assets_path = stage / LINUX_ASSETS
    assets = json.loads(assets_path.read_text())
    assets["setup_packages"] = [SETUP_PACKAGES + "/" + package["file"] for package in lock["packages"]]
    assets_path.write_text(json.dumps(assets, indent=2) + "\n")


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as file:
        for data in iter(lambda: file.read(1024 * 1024), b""): value.update(data)
    return value.hexdigest()


FIRMWARE_LOCK = ROOT / "scripts/firmware/ovmf/firmware-lock.json"
FIRMWARE_BUILD = ROOT / "target/firmware/ovmf"
FIRMWARE_NOTICES = "linux/qemu/share/edk2-x86_64-code.fd.licenses.txt"


def stage_firmware(stage, build=FIRMWARE_BUILD, lock_path=FIRMWARE_LOCK):
    """Replace QEMU's stock OVMF with the one scripts/firmware/ovmf builds, checked by hash first."""
    lock = json.loads(lock_path.read_text())
    files = {LINUX_FIRMWARE: (build / "edk2-x86_64-code.fd", lock["edk2-x86_64-code.fd"]["sha256"]),
             FIRMWARE_NOTICES: (build / "edk2-x86_64-code.fd.licenses.txt",
                                lock["edk2-x86_64-code.fd.licenses.txt"]["sha256"])}
    for source, expected in files.values():
        if source.is_symlink() or not source.is_file() or digest(source) != expected:
            raise ValueError(f"{source} is missing or differs from {lock_path.name}; "
                             "build it with scripts/firmware/ovmf/build.sh")
    if not (stage / LINUX_FIRMWARE).is_file():
        raise ValueError("the runtime stage has no QEMU firmware to replace")
    for relative, (source, _) in files.items():
        shutil.copyfile(source, stage / relative)


QEMU_BUILD_LOCK = ROOT / "scripts/windows/qemu-build-lock.json"
QEMU_STOCK_LOCK = ROOT / "scripts/windows/qemu-source-lock.json"
QEMU_NOTICES = "linux/qemu/licenses"
QEMU_SOURCE_NOTICE = QEMU_NOTICES + "/SOURCE.txt"


def qemu_build():
    """The folder scripts/windows/build-qemu.sh writes the patched QEMU to, built first when needed."""
    subprocess.run(["bash", str(ROOT / "scripts/windows/build-qemu.sh"), str(ROOT / "target")], check=True)
    return ROOT / "target/qemu-windows" / json.loads(QEMU_BUILD_LOCK.read_text())["qemu"]["version"]


def stage_qemu(stage, build, stock_lock=QEMU_STOCK_LOCK):
    """Replace the stock QEMU program with the one build-qemu.sh builds from the same release, as
    LINUX_QEMU, and add its licenses, patches and source notice; linux/assets.json then names it.
    The stock program and DLLs go: the build links everything statically and refuses to import
    any DLL Windows does not provide. The stock package's other files (data, licenses) stay. A
    stage an earlier run already changed is staged again the same way."""
    program, licenses = build / "qemu-system-x86_64.exe", build / "licenses"
    if program.is_symlink() or not program.is_file() or not (build / ".complete").is_file():
        raise ValueError(f"{program} is missing or unfinished; build it with scripts/windows/build-qemu.sh")
    if build.name != json.loads(stock_lock.read_text())["version"]:
        raise ValueError(f"QEMU {build.name} differs from the stock release in {stock_lock.name}")
    if (not (licenses / "SOURCE.txt").is_file() or not any((licenses / "patches").glob("*.patch"))
            or any(path.is_symlink() for path in licenses.rglob("*"))):
        raise ValueError(f"the QEMU licenses in {licenses} are incomplete")
    pe(program)
    if not any((stage / path).is_file() for path in (STOCK_QEMU, LINUX_QEMU)):
        raise ValueError("the runtime stage has no QEMU to replace")
    assets_path = stage / LINUX_ASSETS
    assets = json.loads(assets_path.read_text())
    if assets.get("qemu") not in {STOCK_QEMU, LINUX_QEMU}:
        raise ValueError(f"{LINUX_ASSETS} names an unexpected QEMU program")
    target = stage / QEMU_NOTICES
    if target.exists():
        shutil.rmtree(target)
    shutil.copytree(licenses, target)
    shutil.copyfile(program, stage / LINUX_QEMU)
    (stage / STOCK_QEMU).unlink(missing_ok=True)
    for library in (stage / LINUX_QEMU).parent.glob("*.dll"):
        library.unlink()
    assets["qemu"] = LINUX_QEMU
    assets_path.write_text(json.dumps(assets, indent=2) + "\n")


def rustc(*arguments, root=ROOT):
    """The compiler Cargo uses: RUSTC when set, else the toolchain the checkout pins."""
    command = [os.environ.get("RUSTC") or "rustc", *arguments]
    return subprocess.run(command, cwd=root, check=True, capture_output=True, text=True).stdout


def rust_sysroot(root=ROOT):
    """The toolchain's folder; the standard library's sources, when installed, are under it."""
    return Path(rustc("--print", "sysroot", root=root).strip())


def rust_commit(root=ROOT):
    """The compiler's commit, which names the standard library's sources in its own build."""
    for line in rustc("-vV", root=root).splitlines():
        if line.startswith("commit-hash: "):
            commit = line.removeprefix("commit-hash: ").strip()
            if re.fullmatch(r"[0-9a-f]{40}", commit):
                return commit
    raise ValueError("rustc -vV names no commit")


def cargo_home():
    return Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")


def reproducible_rustflags(root=ROOT, cargo=None, sysroot=None, commit=None):
    """Where the checkout, Cargo's sources and the toolchain live (a home folder names its user) never
    reaches the program: the same source and version then give the same bytes from any folder or Mac.
    The standard library's sources keep the name its prebuilt code uses, with or without rust-src
    installed (rustc otherwise points them into the local copy); the later prefix wins."""
    cargo = Path(cargo or cargo_home())
    sysroot = Path(sysroot or rust_sysroot(root))
    commit = commit or rust_commit(root)
    return [f"--remap-path-prefix={root}=/cm", f"--remap-path-prefix={cargo}=/cargo",
            f"--remap-path-prefix={sysroot}=/rust",
            f"--remap-path-prefix={sysroot}/lib/rustlib/src/rust=/rustc/{commit}"]


# Each of these, set in the environment, would take the place of the flags above (Cargo uses the first
# it finds), so the build drops them and gives Cargo its own.
OVERRIDING_RUSTFLAGS = ("CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS",
                        "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS")


def linux_build_env(target, flags, environ=None):
    env = {name: value for name, value in (os.environ if environ is None else environ).items()
           if name not in OVERRIDING_RUSTFLAGS}
    env["CARGO_TARGET_DIR"] = str(target)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return env


def linux_build(package, *options):
    """A program of this source for the accounts' x86_64 Linux, built with cargo-zigbuild on every run,
    from scratch in a folder of its own: compiled pieces a copied target/ brought along once gave the
    same source other bytes."""
    target = ROOT / "target/linux-programs" / package
    shutil.rmtree(target, ignore_errors=True)
    env = linux_build_env(target, reproducible_rustflags())
    subprocess.run(["cargo", "zigbuild", "--locked", "--release", "--target", "x86_64-unknown-linux-musl",
                    "-p", package, "--bin", package, *options], cwd=ROOT, check=True, env=env)
    return target / f"x86_64-unknown-linux-musl/release/{package}"


def build_folders():
    """Folders of this Mac a shipped Linux program must not name."""
    folders = [ROOT, Path.home(), cargo_home(), rust_sysroot()]
    return [str(folder) for folder in folders] + ["/Users/", "/Volumes/"]


def refuse_build_folders(program, folders=None):
    data = program.read_bytes()
    for folder in build_folders() if folders is None else folders:
        if len(folder) >= 4 and folder.encode() in data:
            raise ValueError(f"{program.name} names {folder}, a folder of the Mac that built it; "
                             "a Rust flag in the environment or the profile may have undone the remapping")


def desktop_display_build():
    """Claude Desktop's display program."""
    return linux_build("cm-desktop-display")


def guest_bridge_build():
    """The guest bridge; its guest feature is the Linux side (the default host side is the daemon's)."""
    return linux_build("cm-guest-bridge", "--no-default-features", "--features", "guest")


def stage_linux_program(stage, program, path, key, folders=None):
    """`program` at `path`, named `key` in assets.json; the daemon uses it only with the hash the signed
    inventory gives it. Checked to be an x86_64 Linux program that names no folder of this Mac before the
    stage changes, and replacing whatever the stage held there: a stage's own copy never ships."""
    if program.is_symlink() or not program.is_file():
        raise ValueError(f"{program} is missing; build it with cargo zigbuild for x86_64-unknown-linux-musl")
    with program.open("rb") as file:
        head = file.read(20)
    # ELF, 64-bit, little-endian, e_machine EM_X86_64.
    if head[:4] != b"\x7fELF" or head[4] != 2 or head[5] != 1 or struct.unpack_from("<H", head, 18)[0] != 62:
        raise ValueError(f"{program.name} is not an x86_64 Linux program")
    refuse_build_folders(program, folders)
    assets_path = stage / LINUX_ASSETS
    assets = json.loads(assets_path.read_text())
    target = stage / path
    target.parent.mkdir(parents=True, exist_ok=True)
    if target.is_symlink() or target.exists():
        target.unlink()
    shutil.copyfile(program, target)
    if digest(target) != digest(program):
        raise ValueError(f"{path} in the stage is not the program just built")
    assets[key] = path
    assets_path.write_text(json.dumps(assets, indent=2) + "\n")


def released_bridges(path=RELEASED_BRIDGES):
    """The listed bridges' SHA-256s, in order: lowercase hex, each once, at most 64 (the daemon's limit)."""
    entries = json.loads(path.read_text())["bridges"]
    hashes = [entry["sha256"] for entry in entries]
    if (len(hashes) > 64 or len(set(hashes)) != len(hashes)
            or not all(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) for value in hashes)):
        raise ValueError(f"{path.name} must list at most 64 distinct lowercase SHA-256s")
    return hashes


def stage_previous_bridges(stage, bridge, path=RELEASED_BRIDGES):
    """Names the bridges earlier releases shipped in assets.json, which the inventory signs. The one
    built now is left out; once it has shipped, it belongs in the list (docs/release.md)."""
    shipped = digest(bridge)
    previous = [value for value in released_bridges(path) if value != shipped]
    assets_path = stage / LINUX_ASSETS
    assets = json.loads(assets_path.read_text())
    assets["previous_helpers"] = previous
    assets_path.write_text(json.dumps(assets, indent=2) + "\n")
    if len(previous) == len(released_bridges(path)):
        print(f"this release's guest bridge {shipped} is new: once it ships, add it to {path.name}",
              file=sys.stderr)
    return previous


def check_linux_programs(stage, built, path=RELEASED_BRIDGES):
    """Right before signing: every Linux program of this source is the one built now, and assets.json
    points at them and names the bridges earlier releases shipped."""
    assets = json.loads((stage / LINUX_ASSETS).read_text())
    if assets.get("helper") != LINUX_BRIDGE or assets.get("desktop_display") != LINUX_DESKTOP:
        raise ValueError("linux/assets.json does not name the Linux programs built from this source")
    shipped = digest(built[LINUX_BRIDGE])
    if assets.get("previous_helpers") != [value for value in released_bridges(path) if value != shipped]:
        raise ValueError(f"linux/assets.json does not name the bridges {path.name} lists")
    for path, program in built.items():
        if digest(stage / path) != digest(program):
            raise ValueError(f"{path} in the stage is not the program built from this source")


def check_guest_packages(stage, lock_path=GUEST_PACKAGES_LOCK):
    """The stage's Debian packages are exactly the locked ones, so a lock update cannot ship with an
    older stage's packages."""
    lock = json.loads(lock_path.read_text())["packages"]
    expected = {package["file"]: package["sha256"] for package in lock}
    folder = stage / GUEST_PACKAGES
    found = {path.name for path in folder.iterdir()} if folder.is_dir() else set()
    if found != set(expected):
        raise ValueError(f"{GUEST_PACKAGES} differs from {lock_path.name}: "
                         f"missing {sorted(set(expected) - found)}, extra {sorted(found - set(expected))}")
    for name, sha256 in expected.items():
        path = folder / name
        if path.is_symlink() or not path.is_file() or digest(path) != sha256:
            raise ValueError(f"{GUEST_PACKAGES}/{name} differs from {lock_path.name}")
    assets = json.loads((stage / LINUX_ASSETS).read_text())
    if sorted(assets.get("packages", [])) != sorted(f"{GUEST_PACKAGES}/{name}" for name in expected):
        raise ValueError(f"linux/assets.json does not list the packages of {lock_path.name}")


def stage_desktop_display(stage, program, folders=None):
    stage_linux_program(stage, program, LINUX_DESKTOP, "desktop_display", folders)


def stage_guest_bridge(stage, program, folders=None):
    stage_linux_program(stage, program, LINUX_BRIDGE, "helper", folders)


def xray_build():
    """The folder scripts/xray/build.py writes the pinned Xray-core to, built first when needed."""
    script = [sys.executable, "-I", str(XRAY_SCRIPT)]
    subprocess.run(script + ["build"], check=True)
    return Path(subprocess.check_output(script + ["output"], text=True).strip())


def stage_xray(stage, build, lock_path=XRAY_LOCK):
    """xray.exe next to cm-daemon.exe, which starts it from there, and its licenses; checked
    against the lock before the stage changes."""
    expected = json.loads(lock_path.read_text())["outputs"]["windows-amd64"]
    program, licenses = build / expected["file"], build / "licenses"
    if program.is_symlink() or not program.is_file() or digest(program) != expected["sha256"]:
        raise ValueError(f"{program} is missing or differs from {lock_path.name}; "
                         "build it with scripts/xray/build.py")
    if any(not (licenses / name).is_file() for name in XRAY_LICENSE_FILES):
        raise ValueError(f"the Xray-core licenses in {licenses} are incomplete")
    pe(program)
    target = stage / XRAY_LICENSES
    if target.exists():
        shutil.rmtree(target)
    target.mkdir(parents=True)
    for name in XRAY_LICENSE_FILES:
        shutil.copyfile(licenses / name, target / name)
    shutil.copyfile(program, stage / XRAY)


def pe(path, allowed_machines=(0x8664,)):
    with path.open("rb") as file:
        head = file.read(64)
        if head[:2] != b"MZ": raise ValueError(f"not a Windows executable: {path.name}")
        offset = struct.unpack_from("<I", head, 60)[0]
        if offset > 1024 * 1024: raise ValueError("invalid PE header offset")
        file.seek(offset)
        header = file.read(6)
        if header[:4] != b"PE\0\0" or struct.unpack_from("<H", header, 4)[0] not in allowed_machines:
            raise ValueError(f"unsupported Windows executable architecture: {path.name}")


# Every cm-runtime-service built with the `helper-test` feature carries this text
# (crates/cm-runtime-service/src/helper_test.rs). Only a test package may contain one, and only
# when asked; release.sh never asks.
HELPER_TEST_MARKER = b"cm-runtime-service helper-test build"


def refuse_helper_test_build(path, allowed, build_id):
    if HELPER_TEST_MARKER not in path.read_bytes():
        return
    if not allowed:
        raise ValueError(f"{path.name} is a helper-test build; release packages must not contain it")
    if "helper-test" not in build_id:
        raise ValueError("a package with a helper-test service needs a build id naming helper-test")


def escape(value):
    return str(value).replace("$", "$$").replace('"', '$\\"')



def safe_relative(value):
    if not isinstance(value, str) or not value or len(value.split("/")) > 64:
        return False
    for part in value.split("/"):
        base = part.split(".")[0].upper()
        if (not part or part in {".", ".."} or not part.isascii()
                or part.endswith((".", " ")) or any(ord(c) < 32 for c in part)
                or any(c in value for c in '\\:\0<>"|?*')
                or base in {"CON", "PRN", "NUL", "AUX", "CONIN$", "CONOUT$"}
                or re.fullmatch(r"(?:COM|LPT)[1-9]", base)):
            return False
    return True


def inventory(stage, hash_files=True):
    members = []
    names = set()
    for path in sorted(stage.rglob("*")):
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode):
            raise ValueError("runtime inventory contains a symbolic link")
        if stat.S_ISDIR(info.st_mode):
            continue
        relative = path.relative_to(stage).as_posix()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not safe_relative(relative):
            raise ValueError("unsafe runtime inventory member")
        if relative.lower() in names:
            raise ValueError("case-colliding runtime inventory members")
        names.add(relative.lower())
        if relative not in {"runtime-release.json", "runtime-release.sig"}:
            before = (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
            sha256 = digest(path) if hash_files else None
            after = path.stat()
            if before != (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
                raise ValueError("runtime inventory changed during hashing")
            members.append({"path": relative, "size": info.st_size, "sha256": sha256})
    return members


def validate_manifest(manifest):
    if (manifest["version"] != 1 or manifest["platform"] != "windows-x86_64"
            or manifest["data_directory"] != "dev.zoe.claude-manager"
            or not 1 <= len(manifest["files"]) <= 200000
            or not 1 <= len(manifest["build_id"]) <= 80):
        raise ValueError("invalid release manifest")
    members = manifest["files"]
    by_path = {m["path"]: m for m in members}
    if len(by_path) != len(members) or len({m["path"].lower() for m in members}) != len(members):
        raise ValueError("duplicate release member")
    if sum(m["size"] for m in members) > 128 * 1024**3:
        raise ValueError("release exceeds size limit")
    for member in members:
        if (not safe_relative(member["path"]) or type(member["size"]) is not int or member["size"] < 0
                or not re.fullmatch(r"[0-9a-f]{64}", member["sha256"])):
            raise ValueError("invalid release member")
    if set(manifest) != {"version", "platform", "build_id", "data_directory", "files", "linux"}:
        raise ValueError("unexpected release manifest keys")
    if any(m["role"] not in ROLES or "publisher" in m for m in members):
        raise ValueError("unexpected runtime asset role")
    if (any(m["role"] == "browser" for m in members)
            and not {BROWSER_PROGRAM, BROWSER_MANIFEST} <= {m["path"] for m in members if m["role"] == "browser"}):
        raise ValueError("the browser core misses its program or file list")
    if sum(m["role"] == "service" for m in members) != 1:
        raise ValueError("release requires exactly one service")
    if STOCK_QEMU.lower() in {m["path"].lower() for m in members}:
        raise ValueError("the stock QEMU program would ship beside the built one")
    required = [(manifest["linux"]["qemu"], "linux_qemu"),
                (manifest["linux"]["firmware_code"], "linux_firmware")]
    for path, role in required:
        if by_path.get(path, {}).get("role") != role:
            raise ValueError("missing typed runtime asset: " + role)


def bundled_text(path, what):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or not 1 <= info.st_size <= 128 * 1024:
        raise ValueError(f"the bundled {what} is missing or invalid")
    return path.read_bytes().decode("utf-8")


def qemu_license(stage):
    """Where the bundled QEMU's source and changes are, then its license."""
    return (bundled_text(stage / QEMU_SOURCE_NOTICE, "QEMU source notice").strip() + "\n\n"
            + bundled_text(stage / QEMU_LICENSE, "QEMU license"))


def license_page(stage):
    """The installer's license page: QEMU's license, then Xray-core's notice, source offer and MPL."""
    licenses = stage / XRAY_LICENSES
    xray = "\n\n".join(bundled_text(licenses / name, "Xray-core " + name).strip()
                        for name in ("SOURCE.txt", "LICENSE"))
    return ("Claude Manager\n\nCopyright 2026 Claude Manager contributors. Claude Manager is licensed under "
            "the Apache License, Version 2.0 (https://www.apache.org/licenses/LICENSE-2.0). Its source "
            "code and the notices for every third-party component it includes are at "
            "https://github.com/zoefix/claude-manager.\n\n"
            "Uninstalling Claude Manager keeps your accounts and their data. "
            "Claude Manager includes QEMU and Xray-core; their licenses follow.\n\n" + qemu_license(stage)
            + "\n\n" + "=" * 72 + "\nXray-core\n" + "=" * 72 + "\n\n" + xray + "\n")


def role(relative, path):
    if relative == "cm-runtime-service.exe": return "service"
    if relative in {"cm.exe", "cm-daemon.exe", "claude-manager.exe"}: return "client"
    if relative == LINUX_QEMU: return "linux_qemu"
    if relative == LINUX_FIRMWARE: return "linux_firmware"
    if relative.startswith("browser/"): return "browser"
    if relative.startswith("linux/qemu/") and path.suffix.lower() in {".exe", ".dll"}: return "library"
    # The daemon starts Xray-core; the service never does. "client" would let it open the service's
    # pipe as the app and "library" would open it to QEMU's AppContainer, so it stays plain data:
    # signed and hashed in the inventory, with no service privilege.
    return "data"


def write_includes(stage, manifest, work):
    all_paths = [m["path"] for m in manifest["files"]] + ["runtime-release.json", "runtime-release.sig"]
    controlled = {m["path"] for m in manifest["files"] if m["role"] in {"client", "service"}}
    if not controlled <= set(CONTROL_FILES) or not set(CONTROL_FILES) <= set(all_paths):
        raise ValueError("the installer's control files differ from the inventory's client and service files")
    (work / "payload.nsh").write_text(payload_include(stage, all_paths))
    (work / "remove.nsh").write_text(removal_include(all_paths))


def payload_include(stage, all_paths):
    payload = []
    for relative in sorted(all_paths):
        if relative in CONTROL_FILES:
            continue
        path = stage / relative
        parent = path.parent.relative_to(stage).as_posix().replace("/", "\\")
        target = "$INSTDIR" if parent == "." else "$INSTDIR\\" + escape(parent)
        payload.extend([f'SetOutPath "{target}"', f'File "{escape(path)}"'])
    payload.append("!insertmacro PayloadWritten")
    payload += [f'!insertmacro ControlNew "{name}" "{escape(stage / name)}"' for name in CONTROL_FILES]
    payload.append("!insertmacro PayloadWritten")
    payload += [f'!insertmacro ControlSwap "{name}"' for name in CONTROL_FILES]
    payload.append("${If} $SwapFailed == 1")
    payload += [f'  !insertmacro ControlUndo "{name}"' for name in reversed(CONTROL_FILES)]
    payload.append("${Else}")
    payload += [f'  !insertmacro ControlDone "{name}"' for name in CONTROL_FILES]
    payload.append("${EndIf}")
    return "\n".join(payload) + "\n"


# The folders a release owns whole (crates/cm-runtime-service/src/payload_prune.rs): the uninstaller
# removes them with whatever else is in them.
RELEASE_FOLDERS = ("browser", "linux", "mcp", "xray-core")


def removal_include(all_paths):
    removal = [f'Delete "$INSTDIR\\{escape(p.replace(chr(47), chr(92)))}"' for p in sorted(all_paths)]
    # What an interrupted update may leave beside the control files, and beside the other files
    # outside the release folders an interrupted patch (scripts/windows/patch_package.py) staged or
    # moved aside.
    for name in CONTROL_FILES:
        removal += [f'Delete "$INSTDIR\\{name}.cm-new"', f'Delete "$INSTDIR\\{name}.cm-old-*"']
    for path in sorted(all_paths):
        if path.split("/")[0] in RELEASE_FOLDERS:
            continue
        name = escape(path.replace("/", "\\"))
        removal.append(f'Delete "$INSTDIR\\{name}.cm-patch-*"')
        if path not in CONTROL_FILES:
            removal.append(f'Delete "$INSTDIR\\{name}.cm-old-*"')
    directories = set()
    for relative in all_paths:
        parent = Path(relative).parent
        while str(parent) != ".":
            directories.add(parent.as_posix())
            parent = parent.parent
    removal += [f'RMDir "$INSTDIR\\{escape(p.replace(chr(47), chr(92)))}"'
                for p in sorted(directories, key=lambda p: (len(p.split("/")), p), reverse=True)]
    return "\n".join(removal) + "\n"


def checked_browser_core(core):
    core = core.resolve()
    manifest = core / "cm-browser-manifest.json"
    if not (core / "chrome.exe").is_file() or not manifest.is_file() or manifest.stat().st_size > 4 * 1024**2:
        raise ValueError(f"{core} is not a packaged browser core")
    metadata = json.loads(manifest.read_bytes())
    if (metadata.get("version") != 1 or metadata.get("platform") != "windows-x64"
            or metadata.get("gate_build") is not False
            or type(metadata.get("fingerprint_algorithm")) is not int
            or metadata["fingerprint_algorithm"] != 2):
        raise ValueError(f"{core} is not a production Windows browser core with fingerprint v2")
    missing = [name for name in BROWSER_FEATURES if type(metadata.get(name)) is not int or metadata[name] != 1]
    if missing:
        raise ValueError(f"{core} holds an old browser core without {', '.join(missing)}; use one that "
                         "scripts/browser/windows-build/core_package.py packaged from the current sources")
    return core


def stage_browser(stage, core):
    """The stage holds exactly this build's browser core, or none."""
    core = checked_browser_core(core) if core is not None else None
    target = stage / "browser"
    if target.exists():
        shutil.rmtree(target)
    if core is None:
        return
    # An APFS clone: each file keeps one link, which the inventory requires.
    subprocess.run(["cp", "-cR", str(core), str(target)], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", type=Path)
    parser.add_argument("--release", type=Path, required=True)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--build-id", default="cm-windows-20261016")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--browser", type=Path, help="A core packaged by windows-build/core_package.py")
    parser.add_argument("--helper-test-build", action="store_true",
                        help="Test PCs only: accept a cm-runtime-service built with the helper-test feature")
    args = parser.parse_args()
    if args.stage.is_symlink() or not args.stage.is_dir():
        raise ValueError("runtime stage must be an existing real directory")
    stage, release = args.stage.resolve(), args.release.resolve()
    if args.key.resolve().is_relative_to(stage):
        raise ValueError("private signing key must remain outside the runtime payload")
    stage_browser(stage, args.browser)
    stage_firmware(stage)
    stage_qemu(stage, qemu_build())
    stage_xray(stage, xray_build())
    built = {LINUX_DESKTOP: desktop_display_build(), LINUX_BRIDGE: guest_bridge_build()}
    stage_desktop_display(stage, built[LINUX_DESKTOP])
    stage_guest_bridge(stage, built[LINUX_BRIDGE])
    stage_previous_bridges(stage, built[LINUX_BRIDGE])
    subprocess.run([sys.executable, "-I", str(ROOT / "scripts/mcp/stage.py"), "stage",
                    "--platform", "windows-x64", "--output", str(stage / "mcp/chrome-devtools")],
                   check=True)
    inventory(stage, hash_files=False)
    if args.output.resolve().is_relative_to(stage):
        raise ValueError("installer output must be outside the runtime stage")
    for name in PROGRAMS:
        source = release / (name + ".exe")
        pe(source)
        refuse_helper_test_build(source, args.helper_test_build, args.build_id)
        shutil.copy2(source, stage / source.name)
    stage_plugin_host(stage, release / "cm-plugin-host.exe")
    pe(stage / LINUX_QEMU)
    license_text = license_page(stage)
    windows = ROOT / "scripts/windows"
    shutil.copy2(windows / "install-acl.ps1", stage / "installer/install-acl.ps1")
    shutil.copy2(windows / "install-runtime.ps1", stage / "installer/install-runtime.ps1")
    stage_setup_packages(stage)
    check_linux_programs(stage, built)
    check_guest_packages(stage)
    members = inventory(stage)
    for member in members:
        member["role"] = role(member["path"], stage / member["path"])
    manifest = {"version": 1, "platform": "windows-x86_64", "build_id": args.build_id,
        "data_directory": "dev.zoe.claude-manager", "files": members,
        "linux": {"qemu": LINUX_QEMU, "firmware_code": LINUX_FIRMWARE}}
    validate_manifest(manifest)
    metadata = stage / "runtime-release.json"
    manifest_bytes = (json.dumps(manifest, sort_keys=True, separators=(",", ":")) + "\n").encode()
    if len(manifest_bytes) > 4 * 1024 * 1024:
        raise ValueError("release manifest exceeds service limit")
    metadata.write_bytes(manifest_bytes)
    openssl = "/opt/homebrew/opt/openssl@3/bin/openssl"
    public = subprocess.check_output([openssl, "pkey", "-in", str(args.key.resolve()), "-pubout", "-outform", "DER"])
    if public[:12] != bytes.fromhex("302a300506032b6570032100") or public[12:] != (windows / "release-public-key.bin").read_bytes():
        raise ValueError("signing key does not match the embedded release public key")
    subprocess.run([openssl, "pkeyutl", "-sign", "-rawin", "-inkey", str(args.key.resolve()),
                    "-in", str(metadata), "-out", str(stage / "runtime-release.sig")], check=True)
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    work = output.parent / "nsis"
    work.mkdir(exist_ok=True)
    signature = stage / "runtime-release.sig"
    if signature.stat().st_size != 64:
        raise ValueError("invalid Ed25519 signature length")
    signature_hash = digest(signature)
    public_path = work / "release-public.der"
    public_path.write_bytes(public)
    subprocess.run([openssl, "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                    "-inkey", str(public_path), "-in", str(metadata), "-sigfile", str(signature)], check=True)
    write_includes(stage, manifest, work)
    license_path = work / "license.txt"
    license_path.write_text(license_text, encoding="utf-8")
    command = ["makensis", "-V2", "-DOUTPUT=" + str(output), "-DAPP_VERSION=" + app_version(),
        "-DPAYLOAD=" + str(work / "payload.nsh"),
        "-DREMOVE_PAYLOAD=" + str(work / "remove.nsh"), "-DLICENSE=" + str(license_path),
        "-DICON=" + str(ROOT / "apps/desktop/src-tauri/icons/icon.ico"),
        "-DBOOTSTRAP=" + str(stage / "cm-runtime-service.exe"),
        "-DBOOTSTRAP_VC=" + str(stage / "installer/vc_redist.x64.exe"),
        str(windows / "installer.nsi")]
    # makensis aborts with std::bad_alloc under the C locale.
    subprocess.run(command, check=True, env={**os.environ, "LC_ALL": "en_US.UTF-8"})
    if inventory(stage) != [{k: v for k, v in m.items() if k in {"path", "size", "sha256"}} for m in members]:
        raise ValueError("runtime payload changed during installer creation")
    if metadata.read_bytes() != manifest_bytes or digest(signature) != signature_hash:
        raise ValueError("release manifest changed during installer creation")
    (output.parent / (output.name + ".sha256")).write_text(digest(output) + "  " + output.name + "\n")
    print(json.dumps({"installer": str(output), "sha256": digest(output), "size": output.stat().st_size}))


if __name__ == "__main__":
    main()
