#!/usr/bin/env python3
"""Stage and sign a self-contained native browser without changing any installed app."""

import argparse
import base64
import ctypes
import hashlib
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

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).parent / "build"))
from apply_patches import ROOT as GUARD_ROOT, SOURCE, validate
from dcheck_guard import require_dchecks_off
from prepare_support import preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space
MAIN = "Chromium.app/Contents/MacOS/Chromium"
MANIFEST = "Chromium.app/Contents/Resources/cm-browser-manifest.json"
SIGNATURE = "Chromium.app/Contents/_CodeSignature/CodeResources"
MAGIC = {b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xca\xfe\xba\xbe"}
ENTITLEMENTS = ROOT / "macos"
RESERVE = 37 * 1024**3
WORKSPACE = 128 * 1024**2
RESIGN_MARGIN = 4 * 1024**3
SIGN_ATTEMPTS = 3
INCOMPLETE = ".cm-refresh-incomplete.json"
DEVTOOLS_READY = b'{"v":1,"event":"ready","spawn_broker":1,"devtools":1}'
LOCAL_SERVICES_READY = b'{"v":1,"event":"ready","spawn_broker":1,"devtools":1,"local_services":1}'
PROFILE_CRYPTO_READY = b'{"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":1,"format":1}'
LAN_ACCESS_PAGE = b'<meta name="cm-lan-access" content="1">'


def require_profile_crypto(source):
    module = source / "libchrome_dll.dylib"
    info = module.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError("Account encryption requires the built browser module")
    count, tail = 0, b""
    with module.open("rb") as stream:
        if stream.read(4) not in MAGIC:
            raise ValueError("Account encryption module is not Mach-O")
        while block := stream.read(1024 * 1024):
            data = tail + block
            count += data.count(PROFILE_CRYPTO_READY)
            tail = data[-(len(PROFILE_CRYPTO_READY)-1):]
    if count != 1:
        raise ValueError("Rebuild account encryption and offline rekey support before packaging")


def count_markers(source, markers):
    """Occurrences of each marker in the built browser module, across read boundaries."""
    module = source / "libchrome_dll.dylib"
    info = module.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError("Packaging requires the built browser control module")
    counts, tails = [0] * len(markers), [b""] * len(markers)
    with module.open("rb") as stream:
        if stream.read(4) not in MAGIC:
            raise ValueError("The browser control module is not Mach-O")
        while block := stream.read(1024 * 1024):
            for index, marker in enumerate(markers):
                combined = tails[index] + block
                counts[index] += combined.count(marker)
                tails[index] = combined[-(len(marker)-1):]
    return counts


def require_devtools(source):
    counts = count_markers(source, (DEVTOOLS_READY, LOCAL_SERVICES_READY))
    if sum(counts) != 1:
        raise ValueError("Rebuild the native private DevTools bridge before packaging")
    return counts[1]


def require_lan_access(source):
    """1 when the module has the local-network page behind lan_off replies; 0 for an older core."""
    count, = count_markers(source, (LAN_ACCESS_PAGE,))
    if count > 1:
        raise ValueError("The browser module carries more than one local-network page marker")
    return count


def files(root):
    result = []
    for directory, names, entries in os.walk(root, followlinks=False):
        base = Path(directory)
        for name in [*names, *entries]:
            path = base / name
            if path.is_symlink() and not path.resolve(strict=True).is_relative_to(root):
                raise ValueError("Browser symlink escapes staged assets")
        result.extend(base / name for name in entries if not (base / name).is_symlink())
    return sorted(result)


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(1024 * 1024):
            value.update(chunk)
    return value.hexdigest()


def sign(path, identity, entitlements=None):
    command = ["/usr/bin/codesign", "--force", "--sign", identity]
    # Notarization needs the hardened runtime and a secure timestamp; ad hoc signing gets neither.
    command += ["--timestamp=none"] if identity == "-" else ["--options", "runtime", "--timestamp"]
    if entitlements:
        command += ["--entitlements", str(ENTITLEMENTS / f"{entitlements}.entitlements")]
    for attempt in range(1, SIGN_ATTEMPTS + 1):
        try:
            subprocess.run(command + [str(path)], check=True)
            return
        except subprocess.CalledProcessError:
            # Apple's timestamp server now and then answers nothing ("A timestamp was expected").
            if identity == "-" or attempt == SIGN_ATTEMPTS:
                raise
            time.sleep(2 * attempt)


def entitlements_for(bundle):
    """The entitlements file (in macos/) a bundle of the core is signed with, as upstream signs
    Chrome: the browser may use the camera and microphone, its renderer and GPU helpers (the
    Aperitif ones too) need V8's JIT, everything else nothing."""
    if bundle.name == "Chromium.app" and bundle.parent.name != "Helpers":
        return "chromium"
    if re.fullmatch(r"Chromium Helper \((?:.+ )?(?:Renderer|GPU)\)\.app", bundle.name):
        return "chromium-jit"
    return None


def require_staging_space(source, parent, reserve=RESERVE):
    assets = [*files(source / "Chromium.app"), *source.glob("*.dylib")]
    sizes = [path.stat().st_size for path in assets]
    required = sum(sizes) + max(sizes, default=0) + WORKSPACE
    if shutil.disk_usage(parent).free < reserve + required:
        raise ValueError("Staging must retain the selected reserve after a full copy and signing workspace")
    return required


def require_reserve(path, reserve=RESERVE):
    if shutil.disk_usage(path).free < reserve:
        raise ValueError("The selected reserve was reached; the partial stage is retained")


def require_refresh_space(destination, size, reserve=RESERVE):
    if shutil.disk_usage(destination).free < reserve + size + WORKSPACE:
        raise ValueError("Refresh must retain the selected reserve and one-file signing workspace")


def owned_file(path, limit=4*1024**2):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, "rb") as stream:
        info = os.fstat(stream.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid()
                or info.st_mode & 0o022 or not 0 < info.st_size <= limit):
            raise ValueError("Expected an owned regular package record")
        data = stream.read(limit+1)
        if len(data) != info.st_size:
            raise ValueError("Package record changed while reading")
        return data


def write_new(path, value):
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "w", encoding="utf-8") as stream:
        os.fchmod(stream.fileno(), 0o600)
        json.dump(value, stream, indent=2)
        stream.write("\n")
        stream.flush()
        os.fsync(stream.fileno())


def replace_record(path, value):
    owned_file(path)
    temporary = path.with_name(path.name + ".tmp-" + uuid.uuid4().hex)
    write_new(temporary, value)
    os.replace(temporary, path)


def asset_tree(root, source=False):
    ordinary, links, directories = {}, {}, set()
    pending = [root / "Chromium.app"] if source else [root]
    while pending:
        path = pending.pop()
        relative = path.relative_to(root)
        if relative == Path(MANIFEST) or "_CodeSignature" in relative.parts:
            continue
        info = path.lstat()
        if info.st_uid != os.geteuid() or (not stat.S_ISLNK(info.st_mode) and info.st_mode & 0o022):
            raise ValueError("Asset path is not owned and protected")
        if stat.S_ISLNK(info.st_mode):
            target = os.readlink(path)
            if os.path.isabs(target) or not path.resolve(strict=True).is_relative_to(root):
                raise ValueError("Asset symlink is not relative and internal")
            links[str(relative)] = target
        elif stat.S_ISDIR(info.st_mode):
            if relative != Path("."):
                directories.add(str(relative))
            pending.extend(path.iterdir())
        elif stat.S_ISREG(info.st_mode):
            if (not source and info.st_nlink != 1) or info.st_uid != os.geteuid() or info.st_mode & 0o022:
                raise ValueError("Asset file is not exclusively owned")
            ordinary[str(relative)] = path
        else:
            raise ValueError("Unexpected asset file type")
    if source:
        for library in root.glob("*.dylib"):
            if library.is_symlink() or not library.is_file():
                raise ValueError("Unexpected component library")
            ordinary[library.name] = library
    return ordinary, links, directories


def same_assets(source, destination):
    expected, links, directories = asset_tree(source, source=True)
    current, current_links, current_directories = asset_tree(destination)
    if set(expected) != set(current) or links != current_links or directories != current_directories:
        raise ValueError("Refresh requires the same relative assets and symlinks as the source")
    return expected, current


def signer_certificate(identity):
    if identity == "-":
        raise ValueError("Refresh requires a named certificate signer")
    output = subprocess.check_output(["/usr/bin/security", "find-identity", "-p", "codesigning"], timeout=30).decode()
    choices = {(fingerprint.lower(), name) for fingerprint, name in re.findall(r'[0-9]+\) ([0-9A-Fa-f]{40}) "([^"\n]+)"', output)
               if fingerprint.lower() == identity.lower() or name == identity}
    if len(choices) != 1:
        raise ValueError("The refresh signer must identify one exact certificate")
    fingerprint, name = choices.pop()
    certificates = subprocess.check_output(["/usr/bin/security", "find-certificate", "-a", "-c", name, "-p"], timeout=30)
    if len(certificates) > 1024**2:
        raise ValueError("Certificate output exceeded its limit")
    candidates = {base64.b64decode(re.sub(rb"\s", b"", value), validate=True)
                  for value in re.findall(rb"-----BEGIN CERTIFICATE-----\s*(.*?)\s*-----END CERTIFICATE-----", certificates, re.S)}
    candidates = {value for value in candidates if hashlib.sha1(value).hexdigest() == fingerprint}
    if len(candidates) != 1:
        raise ValueError("The refresh certificate is missing or ambiguous")
    return hashlib.sha256(candidates.pop()).hexdigest()


def verify_signer(path, expected):
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(path)], check=True, capture_output=True, timeout=60)
    with tempfile.TemporaryDirectory(prefix="cm-stage-certificate-") as name:
        prefix = Path(name) / "certificate-"
        subprocess.run(["/usr/bin/codesign", "--display", "--extract-certificates=" + str(prefix), str(path)], check=True, capture_output=True, timeout=30)
        if hashlib.sha256(owned_file(Path(str(prefix) + "0"), 65536)).hexdigest() != expected:
            raise ValueError("Existing Core was signed by another certificate")


def clone_replace(source, destination, reserve=RESERVE):
    require_refresh_space(destination.parent, source.stat().st_size, reserve)
    info = destination.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid():
        raise ValueError("Refresh target is no longer an owned regular asset")
    temporary = destination.with_name(".cm-refresh-" + uuid.uuid4().hex)
    library = ctypes.CDLL(None, use_errno=True)
    clone = library.clonefile
    clone.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_int]
    clone.restype = ctypes.c_int
    if clone(os.fsencode(source), os.fsencode(temporary), 0) != 0:
        raise OSError(ctypes.get_errno(), "Could not clone the owned Core asset")
    if digest(temporary) != digest(source):
        raise ValueError("Cloned Core asset does not match its source")
    require_reserve(destination.parent, reserve)
    os.replace(temporary, destination)
    require_reserve(destination.parent, reserve)


def owned_stage(destination):
    base = ROOT / "target/browser-native-stage"
    if not destination.is_absolute() or destination.resolve(strict=True) != destination:
        raise ValueError("Refresh requires the canonical owned stage path")
    parts = destination.relative_to(base).parts
    if (len(parts) != 5 or not re.fullmatch(r"[0-9a-f]{32}", parts[0]) or
            parts[1:] != ("CM Browser Verification.app", "Contents", "Resources", "browser")):
        raise ValueError("Refresh is limited to the uninstalled verification stage")
    info = destination.stat()
    if info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise ValueError("The owned stage must remain private")
    return base / parts[0]


def snapshot(root):
    return {str(path.relative_to(root)): (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
            for path in root.rglob("*") for info in [path.lstat()]}


def check_inventory(destination, manifest):
    """Every file of the core but its main program, manifest and outer seal is in <manifest>,
    with its size and SHA-256, and nothing else is."""
    expected = set()
    for entry in manifest["files"]:
        name = entry["path"]
        path = Path(name)
        if path.is_absolute() or str(path) != name or ".." in path.parts or name in expected:
            raise ValueError("Unsafe or duplicate manifest asset")
        info = (destination / path).lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_size != entry["size"] or digest(destination / path) != entry["sha256"]:
            raise ValueError("Existing Core differs from its signed manifest")
        expected.add(name)
    present = {str(path.relative_to(destination)) for path in files(destination)} - {MAIN, MANIFEST, SIGNATURE}
    if expected != present:
        raise ValueError("Existing Core contains unrecorded assets")


def inventory(destination):
    return [{"path": str(path.relative_to(destination)), "size": path.stat().st_size, "sha256": digest(path)}
            for path in files(destination)
            if str(path.relative_to(destination)) not in {MAIN, MANIFEST, SIGNATURE, INCOMPLETE}]


def checked_manifest(destination, revision):
    payload = owned_file(destination / MANIFEST)
    manifest = json.loads(payload)
    if (manifest.get("version") != 1 or manifest.get("platform") != "macos-arm64"
            or manifest.get("gate_build") is not True or manifest.get("source_revision") != revision
            or type(manifest.get("fingerprint_algorithm")) is not int
            or manifest.get("fingerprint_algorithm") not in (1, 2) or manifest.get("spawn_broker") != 1
            or manifest.get("network_ipc") != 1):
        raise ValueError("Only the current pinned diagnostic Core can be refreshed")
    check_inventory(destination, manifest)
    receipt_path = destination.parent / (destination.name + "-receipt.json")
    receipt_bytes = owned_file(receipt_path)
    receipt = json.loads(receipt_bytes)
    if (receipt.get("root") != str(destination) or receipt.get("gate_build") is not True
            or receipt.get("manifest_sha256") != hashlib.sha256(payload).hexdigest()
            or receipt.get("valid", True) is not True):
        raise ValueError("Existing Core has no matching valid staging receipt")
    return payload, receipt_bytes, receipt_path


def refresh(source, destination, identity, gate, revision, reserve=RESERVE):
    owner = owned_stage(destination)
    before = snapshot(destination)
    payload, receipt, receipt_path = checked_manifest(destination, revision)
    expected, current = same_assets(source, destination)
    require_refresh_space(destination, max(path.stat().st_size for path in expected.values()), reserve)
    certificate = signer_certificate(identity)
    verify_signer(destination / "Chromium.app", certificate)
    for path in current.values():
        with path.open("rb") as stream:
            macho = stream.read(4) in MAGIC
        if macho:
            verify_signer(path, certificate)
    if snapshot(destination) != before or owned_file(receipt_path) != receipt:
        raise ValueError("Owned stage changed during refresh preflight")
    history = owner / "package-history"
    history.mkdir(mode=0o700, exist_ok=True)
    info = history.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise ValueError("Package history must be a private owned directory")
    history = history / (uuid.uuid4().hex + ".json")
    write_new(history, {"source_revision":revision,"signer_sha256":certificate,
                        "manifest_utf8":payload.decode(),"receipt_utf8":receipt.decode()})
    marker = destination / INCOMPLETE
    write_new(marker, {"state":"refreshing","history":str(history)})
    marker_identity = (marker.stat().st_dev, marker.stat().st_ino)
    try:
        replace_record(receipt_path, {"root":str(destination),"valid":False,"status":"refreshing","history":str(history)})
        for name, path in sorted(expected.items()):
            clone_replace(path, current[name], reserve=reserve)
        report = finish(source, destination, identity, gate, revision, refreshing=True, reserve=reserve)
        verify_signer(destination / "Chromium.app", certificate)
        for path in current.values():
            with path.open("rb") as stream:
                macho = stream.read(4) in MAGIC
            if macho:
                verify_signer(path, certificate)
        if (marker.lstat().st_dev, marker.lstat().st_ino) != marker_identity:
            raise ValueError("Refresh marker changed")
        marker.unlink()
        same_assets(source, destination)
        report.update({"refresh_owned_stage":True,"history":str(history),"signer_sha256":certificate})
        replace_record(receipt_path, report)
        return report
    except BaseException as error:
        if not marker.exists():
            write_new(marker, {"state":"failed_preserved","history":str(history)})
        replace_record(receipt_path, {"root":str(destination),"valid":False,"status":"failed_preserved",
                                     "history":str(history),"error_type":type(error).__name__})
        raise


def stage(source, destination, identity, diagnostic, refresh_owned_stage=False, policy=None):
    policy = policy or SpacePolicy()
    reserve = (policy.headroom_gib + policy.margin_gib) * 1024**3
    if source.resolve(strict=True) != SOURCE / "out/CmGate":
        raise ValueError("Only the owned pinned Chromium output can be packaged")
    with preparation_lock(GUARD_ROOT):
        before = require_space(GUARD_ROOT, policy)
        environment, revision, _ = validate()
        output = subprocess.check_output([str(SOURCE / "third_party/ninja/ninja"), "-C", str(source), "-n", "chrome"], env=environment, text=True)
        if "ninja: no work to do." not in output:
            raise ValueError("The native Core must be fully rebuilt before packaging")
        needed = require_staging_space(source, destination.parent, reserve)
        if needed > before["available_growth_bytes"]:
            raise ValueError("The selected shared task budget cannot hold the staged core and signing workspace")
        receipt = destination.parent / (destination.name + "-receipt.json")
        try:
            report = _stage(source, destination, identity, diagnostic, revision,
                            refresh_owned_stage, reserve=reserve)
            report.update({"budget_root": str(GUARD_ROOT), "space_before": before,
                           "space_after": require_space(GUARD_ROOT, policy)})
            replace_record(receipt, report)
        except BaseException as error:
            if receipt.exists():
                replace_record(receipt, {"root": str(destination), "valid": False,
                                        "status": "failed_preserved",
                                        "error_type": type(error).__name__})
            raise
        print(json.dumps(report))


def _stage(source, destination, identity, diagnostic, revision=None, refresh_owned_stage=False,
           reserve=RESERVE):
    source = source.resolve(strict=True)
    if not refresh_owned_stage and (destination.exists() or destination.is_symlink()):
        raise ValueError("The staging directory must be new")
    args = (source / "args.gn").read_text()
    if 'target_cpu = "arm64"' not in args or 'target_os = "mac"' not in args:
        raise ValueError("A native macOS arm64 build is required")
    gate = "cm_browser_gate_build = true" in args
    if (not gate and "cm_browser_gate_build = false" not in args) or gate != diagnostic:
        raise ValueError("Diagnostic and production builds must be explicitly distinguished")
    require_dchecks_off(source)
    require_devtools(source)
    require_lan_access(source)
    if revision is None:
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=source.parent.parent, text=True).strip()
    if refresh_owned_stage:
        return refresh(source, destination, identity, gate, revision, reserve)
    require_staging_space(source, destination.parent, reserve)
    destination.mkdir(mode=0o700)
    app = destination / "Chromium.app"
    subprocess.run(["/usr/bin/ditto", "--clone", str(source / "Chromium.app"), str(app)], check=True)
    for library in sorted(source.glob("*.dylib")):
        if library.is_symlink() or not library.is_file():
            raise ValueError("Unexpected component library")
        subprocess.run(["/bin/cp", "-cp", str(library), str(destination / library.name)], check=True)
    if not list(destination.glob("*.dylib")):
        raise ValueError("No component libraries found")
    report = finish(source, destination, identity, gate, revision, reserve=reserve)
    write_new(destination.parent / (destination.name + "-receipt.json"), report)
    return report


def sign_contents(destination, identity, refreshing=False, reserve=RESERVE):
    """Signs every Mach-O file of the stage, then its bundles from the deepest out (each with
    its entitlements), all but Chromium.app itself, which seals the manifest last. Returns the
    largest file's size."""
    app = destination / "Chromium.app"
    largest = max(path.stat().st_size for path in files(destination))
    for path in files(destination):
        require_reserve(destination, reserve)
        if str(path.relative_to(destination)) == INCOMPLETE:
            continue
        path.chmod(0o755 if path.stat().st_mode & 0o111 else 0o644)
        with path.open("rb") as stream:
            macho = stream.read(4) in MAGIC
        if macho:
            if refreshing:
                require_refresh_space(destination, path.stat().st_size, reserve)
            sign(path, identity)
    bundles = sorted([path for path in app.rglob("*")
                      if not path.is_symlink() and path.is_dir() and path.suffix in {".app", ".framework"}],
                     key=lambda path: len(path.parts), reverse=True)
    for path in bundles:
        require_reserve(destination, reserve)
        if refreshing:
            require_refresh_space(destination, largest, reserve)
        sign(path, identity, entitlements_for(path))
    return largest


def finish(source, destination, identity, gate, revision, refreshing=False, reserve=RESERVE):
    from fingerprint.package_version import require_algorithm_v2

    require_algorithm_v2(source / "libchrome_dll.dylib", MAGIC)
    require_algorithm_v2(destination / "libchrome_dll.dylib", MAGIC)
    require_profile_crypto(source)
    require_profile_crypto(destination)
    local_services = require_devtools(destination)
    lan_access = require_lan_access(destination)
    if local_services != require_devtools(source) or lan_access != require_lan_access(source):
        raise ValueError("The staged browser capability differs from its built source")
    app = destination / "Chromium.app"
    largest = sign_contents(destination, identity, refreshing, reserve)
    helpers = []
    roles = {"Chromium Helper": "utility", "Chromium Helper (Renderer)": "renderer", "Chromium Helper (GPU)": "gpu-process"}
    for path in files(destination):
        if path.name in roles and path.parent.name == "MacOS":
            helpers.append({"path": str(path.relative_to(destination)), "role": roles[path.name]})
    if {item["role"] for item in helpers} != set(roles.values()):
        raise ValueError("Native renderer, GPU and utility helpers are required")
    import plistlib
    with (app / "Contents/Info.plist").open("rb") as stream:
        version = plistlib.load(stream)["CFBundleShortVersionString"]
    listed = inventory(destination)
    manifest = {"version": 1, "platform": "macos-arm64", "fingerprint_algorithm": 2, "spawn_broker": 1, "network_ipc": 1,
                "profile_crypto": 1, "profile_rekey": 1,
                "gate_build": gate, "devtools_ipc": 1, "chromium_version": version, "source_revision": revision,
                "files": listed, "helpers": helpers}
    if local_services:
        manifest["local_services_gate"] = local_services
    if lan_access:
        manifest["lan_access"] = lan_access
    path = destination / MANIFEST
    if path.exists():
        replace_record(path, manifest)
    else:
        write_new(path, manifest)
    path.chmod(0o644)
    if refreshing:
        require_refresh_space(destination, largest, reserve)
    sign(app, identity, entitlements_for(app))
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", str(app)], check=True)
    report = {"root": str(destination), "gate_build": gate, "version": version,"source_revision":revision,
              "valid":True,"status":"complete",
              "local_services_gate":local_services,
              "profile_crypto":1,"profile_rekey":1,
              "files": len(listed), "helpers": len(helpers), "manifest_sha256": digest(path)}
    if lan_access:
        report["lan_access"] = lan_access
    return report


def resign(stage, destination, identity):
    """Copies the production core staged at <stage> into the new folder <destination>, signed by
    <identity> instead: for a new signing certificate (Developer ID, and each renewal), without
    the Chromium build. The stage must verify and match its manifest; the copy is signed inside
    out with the hardened runtime, its manifest lists the re-signed files, and every program in
    it must then be <identity>'s."""
    stage = stage.resolve(strict=True)
    destination = destination.absolute()
    if destination.exists() or destination.is_symlink():
        raise ValueError("The staging directory must be new")
    payload = owned_file(stage / MANIFEST)
    manifest = json.loads(payload)
    if (manifest.get("version") != 1 or manifest.get("platform") != "macos-arm64"
            or manifest.get("gate_build") is not False):
        raise ValueError("Only a production core can be re-signed")
    check_inventory(stage, manifest)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", str(stage / "Chromium.app")],
                   check=True, capture_output=True, timeout=600)
    certificate = signer_certificate(identity)
    size = sum(path.stat().st_size for path in files(stage))
    if shutil.disk_usage(destination.parent).free < size + RESIGN_MARGIN:
        raise ValueError("Re-signing needs room for a full copy of the core")
    destination.mkdir(mode=0o700)
    subprocess.run(["/usr/bin/ditto", "--clone", str(stage / "Chromium.app"), str(destination / "Chromium.app")], check=True)
    for library in sorted(stage.glob("*.dylib")):
        if library.is_symlink() or not library.is_file():
            raise ValueError("Unexpected component library")
        subprocess.run(["/bin/cp", "-cp", str(library), str(destination / library.name)], check=True)
    app = destination / "Chromium.app"
    sign_contents(destination, identity, reserve=0)
    manifest["files"] = inventory(destination)
    path = destination / MANIFEST
    replace_record(path, manifest)
    path.chmod(0o644)
    sign(app, identity, entitlements_for(app))
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", str(app)], check=True)
    check_inventory(destination, json.loads(owned_file(path)))
    verify_signer(app, certificate)
    for program in files(destination):
        with program.open("rb") as stream:
            macho = stream.read(4) in MAGIC
        if macho:
            verify_signer(program, certificate)
    report = {"root": str(destination), "gate_build": False, "version": manifest["chromium_version"],
              "source_revision": manifest["source_revision"], "valid": True, "status": "complete",
              "files": len(manifest["files"]), "helpers": len(manifest["helpers"]),
              "manifest_sha256": digest(path), "resigned_from": hashlib.sha256(payload).hexdigest(),
              "signer_sha256": certificate}
    write_new(destination.parent / (destination.name + "-receipt.json"), report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    origin = parser.add_mutually_exclusive_group(required=True)
    origin.add_argument("--source", type=Path)
    origin.add_argument("--resign", type=Path, metavar="STAGE",
                        help="Copy this staged production core to --destination, signed by --identity")
    parser.add_argument("--destination", type=Path, required=True)
    parser.add_argument("--identity", required=True)
    parser.add_argument("--diagnostic", action="store_true")
    parser.add_argument("--refresh-owned-stage", action="store_true",
                        help="Refresh only an owned uninstalled diagnostic verification stage")
    options = parser.parse_args()
    if options.resign:
        if options.diagnostic or options.refresh_owned_stage:
            parser.error("--resign takes no --diagnostic or --refresh-owned-stage")
        print(json.dumps(resign(options.resign, options.destination, options.identity)))
    else:
        stage(options.source, options.destination, options.identity, options.diagnostic,
              options.refresh_owned_stage, SpacePolicy(options.budget_gib, options.headroom_gib))
