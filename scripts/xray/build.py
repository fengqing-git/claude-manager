#!/usr/bin/env python3
"""Build the unmodified Xray-core that Claude Manager bundles, reproducibly, from pinned source.

  build.py build [--output DIR] [--update-lock]   fetch the pinned source and the Go modules it
                                                  compiles, build darwin/arm64 and windows/amd64
                                                  from the source package, check them against the
                                                  lock, write the licenses and the source package
  build.py rebuild [--output DIR]                 inside an unpacked source package: build from it
                                                  offline and check against the lock
  build.py install DIR                            build (when needed) and copy this Mac's program
                                                  to DIR/xray and its licenses to DIR/xray-core/licenses
  build.py verify FILE PLATFORM                   FILE is the locked build for PLATFORM
                                                  (darwin-arm64 also accepts a re-signed copy)
  build.py output                                 print the folder `build` writes to

The flags are upstream's release flags, so the programs are byte-identical to the ones XTLS
publishes for the same tag. The source package carries the Go module archives the build reads
(a file-based GOPROXY), so it builds the same bytes without the network, apart from fetching the
pinned Go toolchain once.
"""

import argparse
import hashlib
import io
import json
import lzma
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

HERE = Path(__file__).resolve().parent
LOCK = HERE / "xray-lock.json"
REPO = HERE.parent.parent
IN_REPO = (REPO / "apps/desktop/src-tauri/tauri.conf.json").is_file()

TARGETS = {
    "darwin-arm64": {"goos": "darwin", "goarch": "arm64", "file": "xray-darwin-arm64"},
    "windows-amd64": {"goos": "windows", "goarch": "amd64", "file": "xray-windows-amd64.exe"},
}
LICENSE_NAMES = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|PATENTS|COPYRIGHT|UNLICENSE)([._-].*)?$", re.I)
LICENSE_FILES = ("LICENSE", "SOURCE.txt", "THIRD-PARTY-NOTICES.txt")


def load_lock():
    return json.loads(LOCK.read_text(encoding="utf-8"))


def digest(path):
    value = hashlib.sha256()
    with Path(path).open("rb") as file:
        for data in iter(lambda: file.read(1024 * 1024), b""):
            value.update(data)
    return value.hexdigest()


def say(message):
    print(message, file=sys.stderr, flush=True)


def default_output():
    target = os.environ.get("CARGO_TARGET_DIR")
    return (Path(target) if target else REPO / "target") / "xray-core"


def tree_name(lock):
    return f"Xray-core-{lock['version']}"


def clean_env(**values):
    """The caller's GOFLAGS, GOENV files and toolchain choices never apply."""
    env = {key: value for key, value in os.environ.items() if not key.startswith(("GO", "CGO"))}
    env.update(GOENV="off", GOWORK="off", CGO_ENABLED="0", GOAMD64="v1", GOARM64="v8.0")
    env.update(values)
    return env


def go_root(lock, toolchains):
    """The pinned Go toolchain, downloaded once through the module proxy."""
    env = clean_env(GOTOOLCHAIN=lock["go"], GOMODCACHE=str(toolchains), GOFLAGS="-modcacherw")
    for key in ("GOPROXY", "GOSUMDB"):
        if key in os.environ:
            env[key] = os.environ[key]
    root = Path(subprocess.run(["go", "env", "GOROOT"], cwd=toolchains.parent, env=env, check=True,
                               capture_output=True, text=True).stdout.strip())
    version = subprocess.run([str(root / "bin/go"), "env", "GOVERSION"], env=clean_env(GOTOOLCHAIN="local"),
                             check=True, capture_output=True, text=True).stdout.strip()
    if version != lock["go"]:
        raise SystemExit(f"Go is {version}, the lock needs {lock['go']}")
    return root


def fetch_source(lock, downloads):
    archive = downloads / f"Xray-core-{lock['commit']}.tar.gz"
    if not archive.is_file() or digest(archive) != lock["source"]["sha256"]:
        downloads.mkdir(parents=True, exist_ok=True)
        partial = archive.with_suffix(".partial")
        say(f"Downloading {lock['source']['url']}")
        with urllib.request.urlopen(lock["source"]["url"], timeout=120) as response, partial.open("wb") as file:
            shutil.copyfileobj(response, file)
        partial.replace(archive)
    if digest(archive) != lock["source"]["sha256"]:
        raise SystemExit(f"{archive} does not match the sha256 in {LOCK.name}")
    return archive


def extract(archive, destination, top):
    """Only plain files and folders below the archive's one top folder."""
    if destination.exists():
        shutil.rmtree(destination)
    destination.mkdir(parents=True)
    with tarfile.open(archive) as tar:
        for member in tar.getmembers():
            path = PurePosixPath(member.name)
            if (path.is_absolute() or ".." in path.parts or path.parts[0] != top
                    or not (member.isfile() or member.isdir())):
                raise SystemExit(f"unexpected archive member {member.name}")
            target = destination.joinpath(*path.parts[1:]) if len(path.parts) > 1 else destination
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            with tar.extractfile(member) as source, target.open("wb") as file:
                shutil.copyfileobj(source, file)
            target.chmod(0o755 if member.mode & 0o111 else 0o644)


def build_targets(lock, root, tree, cache, modcache, proxy, destination):
    destination.mkdir(parents=True, exist_ok=True)
    results = {}
    for target, spec in TARGETS.items():
        output = destination / spec["file"]
        env = clean_env(GOTOOLCHAIN="local", GOOS=spec["goos"], GOARCH=spec["goarch"], GOCACHE=str(cache),
                        GOMODCACHE=str(modcache), GOFLAGS="-modcacherw -mod=readonly", GOPROXY=proxy, GOSUMDB="off")
        say(f"Building Xray-core {lock['version']} for {target}")
        subprocess.run([str(root / "bin/go"), "build", "-o", str(output), "-trimpath", "-buildvcs=false",
                        "-gcflags=" + lock["gcflags"], "-ldflags=" + lock["ldflags"], "./main"],
                       cwd=tree, env=env, check=True)
        results[target] = output
    return results


def collect_modules(fetched, destination):
    """The module proxy files the build read, as a file-based GOPROXY."""
    source = fetched / "cache/download"
    if destination.exists():
        shutil.rmtree(destination)
    for path in sorted(source.rglob("*")):
        relative = path.relative_to(source)
        if (not path.is_file() or relative.parts[0] == "sumdb" or path.suffix in {".lock", ".partial", ".tmp"}
                or relative.as_posix().startswith("golang.org/toolchain/")):
            continue
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)


def prepare_package(lock, root, work, archive):
    """The source package: upstream at the pinned commit plus the module archives it compiles."""
    package = work / f"xray-core-{lock['version']}-src"
    tree = package / tree_name(lock)
    if package.exists():
        shutil.rmtree(package)
    extract(archive, tree, f"Xray-core-{lock['commit']}")
    workflow = (tree / ".github/workflows/release.yml").read_text()
    if lock["upstream_build"] not in workflow:
        raise SystemExit("upstream's release build line changed; review .github/workflows/release.yml and the lock")
    fetched = work / "gomod-fetch"
    if fetched.exists():
        shutil.rmtree(fetched)
    proxy = os.environ.get("GOPROXY", "https://proxy.golang.org,direct")
    build_targets(lock, root, tree, work / "gocache", fetched, proxy, work / "fetch-build")
    collect_modules(fetched, package / "modcache")
    shutil.copyfile(Path(__file__), package / "build.py")
    (package / "README.txt").write_text(readme(lock), encoding="utf-8")
    return package


def readme(lock):
    version = lock["version"]
    return f"""Xray-core {version}: the source of the copies bundled with Claude Manager

{tree_name(lock)}/
    Xray-core at commit {lock['commit']} (tag v{version} of {lock['git']}),
    unmodified.
modcache/
    the Go module archives the darwin/arm64 and windows/amd64 builds compile, laid out as a Go
    module proxy (with each module's license files inside its archive)
build.py
    the script that builds Claude Manager's copies
xray-lock.json
    its pins: source, Go toolchain, build flags and the programs' sha256

Build: python3 build.py rebuild
It needs a Go installation; GOTOOLCHAIN={lock['go']} makes it fetch that toolchain once. Without
the script: run "GOTOOLCHAIN={lock['go']} go env GOROOT" once, then in {tree_name(lock)}/ run this, and again
with GOOS=windows GOARCH=amd64:

  CGO_ENABLED=0 GOOS=darwin GOARCH=arm64 GOTOOLCHAIN=local GOFLAGS=-mod=readonly GOSUMDB=off \\
    GOPROXY=file://$PWD/../modcache <GOROOT>/bin/go build -o xray -trimpath -buildvcs=false \\
    -gcflags="{lock['gcflags']}" -ldflags="{lock['ldflags']}" ./main

These are upstream's release flags: the results match the sha256 values under "outputs" in
xray-lock.json and the programs XTLS publishes for v{version} (the macOS one before Claude
Manager re-signs it). Xray-core is licensed under the Mozilla Public License 2.0
({tree_name(lock)}/LICENSE).
"""


def canonical(path):
    """sha256 of a macOS program with its signature normalised away: a copy re-signed ad hoc, then
    stripped, is the same bytes whatever identity, flags or entitlements signed it before."""
    with tempfile.TemporaryDirectory() as temporary:
        copy = Path(temporary) / "program"
        shutil.copyfile(path, copy)
        subprocess.run(["codesign", "--force", "--timestamp=none", "--sign", "-", str(copy)],
                       check=True, capture_output=True)
        subprocess.run(["codesign", "--remove-signature", str(copy)], check=True, capture_output=True)
        return digest(copy)


def record(target, path):
    entry = {"file": TARGETS[target]["file"], "sha256": digest(path), "size": path.stat().st_size}
    if target == "darwin-arm64":
        entry["signature_stripped_sha256"] = canonical(path)
    return entry


def check_outputs(lock, results, update):
    for target, path in results.items():
        if update:
            lock["outputs"][target] = record(target, path)
            continue
        expected, actual = lock["outputs"].get(target, {}).get("sha256"), digest(path)
        if actual != expected:
            raise SystemExit(f"{path} is not the locked build for {target}: sha256 {actual}, lock {expected}")


def check_same(first, second):
    for target in TARGETS:
        if digest(first[target]) != digest(second[target]):
            raise SystemExit(f"the {target} build from the source package differs from the first build")


def check_minimum_macos(path):
    if not IN_REPO:
        return
    config = json.loads((REPO / "apps/desktop/src-tauri/tauri.conf.json").read_text())
    floor = config["bundle"]["macOS"]["minimumSystemVersion"]
    subprocess.run([sys.executable, "-I", str(REPO / "scripts/macos/check-macos-binary.py"), "binary",
                    str(path), floor], check=True)


def compiled_modules(lock, root, tree, cache, modcache, proxy):
    """(path, version, folder) of every module either program compiles."""
    found = set()
    for spec in TARGETS.values():
        env = clean_env(GOTOOLCHAIN="local", GOOS=spec["goos"], GOARCH=spec["goarch"], GOCACHE=str(cache),
                        GOMODCACHE=str(modcache), GOFLAGS="-modcacherw -mod=readonly", GOPROXY=proxy, GOSUMDB="off")
        output = subprocess.run([str(root / "bin/go"), "list", "-deps", "-f",
                                 "{{with .Module}}{{if not .Main}}{{.Path}} {{.Version}} {{.Dir}}{{end}}{{end}}",
                                 "./main"], cwd=tree, env=env, check=True, capture_output=True, text=True).stdout
        found |= {tuple(line.split(" ", 2)) for line in output.splitlines() if line.strip()}
    return sorted(found)


def module_notices(modules):
    sections = []
    for path, version, folder in modules:
        texts = []
        candidates = sorted(Path(folder).iterdir())
        candidates += sorted((Path(folder) / "LICENSES").iterdir()) if (Path(folder) / "LICENSES").is_dir() else []
        for candidate in candidates:
            if candidate.is_file() and (LICENSE_NAMES.match(candidate.name) or candidate.parent.name == "LICENSES"):
                body = candidate.read_text(encoding="utf-8", errors="replace").strip()
                texts.append(f"--- {candidate.relative_to(folder).as_posix()} ---\n{body}")
        if not texts:
            raise SystemExit(f"compiled module {path} {version} has no license file in its root folder")
        sections.append(f"{'=' * 78}\n{path} {version}\n{'=' * 78}\n" + "\n\n".join(texts))
    header = ("Go modules compiled into the Xray-core programs bundled with Claude Manager\n"
              "(darwin/arm64 and windows/amd64), with their license and notice files.\n\n")
    return header + "\n\n".join(sections) + "\n"


def source_txt(lock):
    mac, windows = lock["outputs"].get("darwin-arm64", {}), lock["outputs"].get("windows-amd64", {})
    return f"""Xray-core {lock['version']}, unmodified
Upstream: {lock['git']} at commit {lock['commit']} (tag v{lock['version']})
License: Mozilla Public License 2.0 (LICENSE). The Go modules compiled into it and their
licenses: THIRD-PARTY-NOTICES.txt.

Claude Manager runs Xray-core as a separate program to reach proxy servers of protocols other
than SOCKS5.

Source code: Xray-core's own release of this version,
  {lock['source_offer']}
exactly the commit above ({lock['source']['url']},
sha256 {lock['source']['sha256']}). Built with Go {lock['go'].removeprefix('go')}, CGO disabled and
upstream's release flags.

Programs built from it (sha256), byte-identical to the ones XTLS publishes for v{lock['version']}:
  macOS arm64    {mac.get('sha256', '?')}
  Windows x64    {windows.get('sha256', '?')}
Claude Manager re-signs the macOS program; with its signature normalised it hashes to
{mac.get('signature_stripped_sha256', '?')}.
"""


def write_licenses(lock, tree, modules, folder):
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    shutil.copyfile(tree / "LICENSE", folder / "LICENSE")
    (folder / "THIRD-PARTY-NOTICES.txt").write_text(module_notices(modules), encoding="utf-8")
    (folder / "SOURCE.txt").write_text(source_txt(lock), encoding="utf-8")


def write_package_lock(lock, package):
    """The package's copy of the lock pins its programs but not itself, which it cannot."""
    copy = json.loads(json.dumps(lock))
    copy["outputs"].pop("source", None)
    (package / "xray-lock.json").write_text(json.dumps(copy, indent=2) + "\n", encoding="utf-8")


def source_epoch(lock):
    from datetime import datetime, timezone
    return int(datetime.strptime(lock["commit_time"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp())


def deterministic_tar(folder, epoch):
    """Sorted members, fixed owner, time and modes: the same tree gives the same bytes."""
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.PAX_FORMAT) as tar:
        paths = [folder] + sorted(folder.rglob("*"), key=lambda p: p.relative_to(folder).as_posix())
        for path in paths:
            name = folder.name if path == folder else f"{folder.name}/{path.relative_to(folder).as_posix()}"
            info = tarfile.TarInfo(name)
            info.mtime, info.uid, info.gid, info.uname, info.gname = epoch, 0, 0, "", ""
            if path.is_dir():
                info.type, info.mode = tarfile.DIRTYPE, 0o755
                tar.addfile(info)
            elif path.is_file() and not path.is_symlink():
                info.size = path.stat().st_size
                info.mode = 0o755 if path.stat().st_mode & 0o111 else 0o644
                with path.open("rb") as file:
                    tar.addfile(info, file)
            else:
                raise SystemExit(f"unexpected file type in the source package: {path}")
    return buffer.getvalue()


def write_source_package(lock, package, destination, update):
    data = deterministic_tar(package, source_epoch(lock))
    archive = destination / f"{package.name}.tar.xz"
    archive.write_bytes(lzma.compress(data, format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=9))
    entry = {"file": archive.name, "tar_sha256": hashlib.sha256(data).hexdigest(),
             "sha256": digest(archive), "size": archive.stat().st_size}
    expected = lock["outputs"].get("source")
    if update:
        lock["outputs"]["source"] = entry
    elif expected is None or expected["tar_sha256"] != entry["tar_sha256"]:
        raise SystemExit(f"the source package differs from the lock: {entry} != {expected}")
    elif expected["sha256"] != entry["sha256"]:
        say(f"note: {archive.name} has the locked content but this xz compresses it differently; "
            "publish the locked file, not this one")
    (destination / (archive.name + ".sha256")).write_text(f"{entry['sha256']}  {archive.name}\n")


def stamp(lock):
    value = hashlib.sha256()
    for path in (LOCK, Path(__file__)):
        value.update(path.read_bytes())
    value.update(json.dumps(lock, sort_keys=True).encode())
    return value.hexdigest()


def build(output, update):
    lock = load_lock()
    if not update and set(lock["outputs"]) != set(TARGETS) | {"source"}:
        raise SystemExit(f"{LOCK.name} has no pinned results; run with --update-lock once and review them")
    final = output / lock["version"]
    if not update and (final / ".complete").is_file() and (final / ".complete").read_text() == stamp(lock):
        say(f"Xray-core {lock['version']} is up to date in {final}")
        return final
    work = output / "work"
    work.mkdir(parents=True, exist_ok=True)
    root = go_root(lock, output / "toolchains")
    archive = fetch_source(lock, output / "downloads")
    package = prepare_package(lock, root, work, archive)
    tree = package / tree_name(lock)
    offline = work / "gomod-offline"
    if offline.exists():
        shutil.rmtree(offline)
    proxy = (package / "modcache").as_uri()
    if final.exists():
        shutil.rmtree(final)
    results = build_targets(lock, root, tree, work / "gocache-offline", offline, proxy, final)
    check_same(results, {t: work / "fetch-build" / s["file"] for t, s in TARGETS.items()})
    check_minimum_macos(results["darwin-arm64"])
    check_outputs(lock, results, update)
    write_package_lock(lock, package)
    write_source_package(lock, package, final, update)
    modules = compiled_modules(lock, root, tree, work / "gocache-offline", offline, proxy)
    write_licenses(lock, tree, modules, final / "licenses")
    if update:
        LOCK.write_text(json.dumps(lock, indent=2) + "\n", encoding="utf-8")
        say(f"Pinned the results in {LOCK}; review the diff")
    (final / ".complete").write_text(stamp(load_lock()))
    for name in sorted(p.name for p in final.iterdir() if not p.name.startswith(".")):
        say(f"  {final / name}")
    return final


def rebuild(output):
    lock = load_lock()
    tree = HERE / tree_name(lock)
    if not (HERE / "modcache").is_dir() or not tree.is_dir():
        raise SystemExit("rebuild runs inside an unpacked source package")
    output.mkdir(parents=True, exist_ok=True)
    root = go_root(lock, output / "toolchains")
    modcache = output / "gomod"
    if modcache.exists():
        shutil.rmtree(modcache)
    results = build_targets(lock, root, tree, output / "gocache", modcache, (HERE / "modcache").as_uri(), output)
    check_outputs(lock, results, update=False)
    say(f"Both programs match {LOCK.name}")


def verify(path, target):
    lock = load_lock()
    expected = lock["outputs"][target]
    if digest(path) == expected["sha256"]:
        return
    if target == "darwin-arm64":
        try:
            if canonical(path) == expected["signature_stripped_sha256"]:
                return
        except subprocess.CalledProcessError:
            pass
    raise SystemExit(f"{path} is not the locked Xray-core {lock['version']} for {target}")


def install(output, destination):
    if sys.platform != "darwin":
        raise SystemExit("install copies the macOS program; Windows packaging takes it from `build`")
    final = build(output, update=False)
    program = destination / "xray"
    destination.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(final / TARGETS["darwin-arm64"]["file"], program)
    program.chmod(0o755)
    verify(program, "darwin-arm64")
    licenses = destination / "xray-core/licenses"
    if licenses.exists():
        shutil.rmtree(licenses)
    shutil.copytree(final / "licenses", licenses)
    say(f"Installed Xray-core in {program}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("build")
    command.add_argument("--output", type=Path, default=None)
    command.add_argument("--update-lock", action="store_true")
    command = commands.add_parser("rebuild")
    command.add_argument("--output", type=Path, default=HERE / "out")
    command = commands.add_parser("install")
    command.add_argument("destination", type=Path)
    command.add_argument("--output", type=Path, default=None)
    command = commands.add_parser("verify")
    command.add_argument("file", type=Path)
    command.add_argument("platform", choices=sorted(TARGETS))
    commands.add_parser("output")
    args = parser.parse_args()
    output = (getattr(args, "output", None) or default_output()).resolve()
    if args.command == "build":
        build(output, args.update_lock)
    elif args.command == "rebuild":
        rebuild(output)
    elif args.command == "install":
        install(output, args.destination.resolve())
    elif args.command == "verify":
        verify(args.file, args.platform)
    else:
        print(output / load_lock()["version"])


if __name__ == "__main__":
    main()
