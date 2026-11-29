import hashlib
import json
import os
import pathlib
import queue
import subprocess
import sys
import tarfile
import threading


def safe_name(name):
    path = pathlib.PurePosixPath(name)
    if (not name or len(name) > 512 or "\\" in name or "\x00" in name or
            path.is_absolute() or any(part in (".", "..") for part in name.split("/"))):
        raise ValueError("unsafe offline bundle path")
    return path


def hash_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as source:
        while True:
            block = source.read(65536)
            if not block:
                return digest.hexdigest()
            digest.update(block)


def receive(work, size, expected):
    if type(size) is not int or not 0 < size <= 256 * 1024 * 1024 or len(expected) != 64:
        raise ValueError("invalid offline bundle envelope")
    archive = os.path.join(work, "offline-hmr.tar.gz")
    digest = hashlib.sha256()
    remaining = size
    with open(archive, "xb") as target:
        while remaining:
            chunk = sys.stdin.buffer.read(min(65536, remaining))
            if not chunk:
                raise ValueError("truncated offline bundle")
            target.write(chunk)
            digest.update(chunk)
            remaining -= len(chunk)
    if digest.hexdigest() != expected:
        raise ValueError("offline bundle checksum mismatch")
    directory = os.path.join(work, "hmr")
    os.mkdir(directory, 0o700)
    total, names = 0, set()
    with tarfile.open(archive, "r:gz") as source:
        for member in source:
            relative = safe_name(member.name)
            if member.name in names or len(names) >= 8192 or not (member.isfile() or member.isdir()):
                raise ValueError("duplicate or non-regular offline bundle member")
            names.add(member.name)
            destination = pathlib.Path(directory).joinpath(*relative.parts)
            if member.isdir():
                destination.mkdir(parents=True, exist_ok=True, mode=0o700)
                continue
            total += member.size
            if member.size < 0 or total > 768 * 1024 * 1024:
                raise ValueError("offline bundle expanded beyond its bound")
            destination.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            with source.extractfile(member) as incoming, open(destination, "xb") as outgoing:
                remaining = member.size
                while remaining:
                    chunk = incoming.read(min(65536, remaining))
                    if not chunk:
                        raise ValueError("truncated offline member")
                    outgoing.write(chunk)
                    remaining -= len(chunk)
            os.chmod(destination, 0o500 if member.name == "node" else 0o400)
    manifest_path = pathlib.Path(directory, "manifest.json")
    if manifest_path.stat().st_size > 1024 * 1024:
        raise ValueError("oversized offline bundle manifest")
    manifest = json.loads(manifest_path.read_text())
    if (manifest.get("version") != 1 or manifest.get("platform") != PINS["platform"] or
            manifest.get("nodeVersion") != PINS["nodeVersion"] or
            manifest.get("workspaceLockSha256") != PINS["workspaceLockSha256"] or
            manifest.get("packages") != PINS["packages"]):
        raise ValueError("offline bundle differs from workspace dependency pins")
    files = manifest.get("files")
    if not isinstance(files, list) or not 0 < len(files) <= 8192:
        raise ValueError("offline bundle lacks exact files")
    declared = set()
    for entry in files:
        relative = safe_name(entry["path"])
        path = pathlib.Path(directory).joinpath(*relative.parts)
        if entry["path"] in declared or not path.is_file() or path.stat().st_size != entry["size"] or hash_file(path) != entry["sha256"]:
            raise ValueError("offline bundle file checksum mismatch")
        declared.add(entry["path"])
    actual = {str(path.relative_to(directory)) for path in pathlib.Path(directory).rglob("*") if path.is_file()}
    if declared | {"manifest.json"} != actual:
        raise ValueError("offline bundle contains undeclared files")
    for package in PINS["packages"]:
        package_json = pathlib.Path(directory, "node_modules", package["name"], "package.json")
        if package_json.stat().st_size > 65536:
            raise ValueError("oversized offline package metadata")
        info = json.loads(package_json.read_text())
        if info.get("name") != package["name"] or info.get("version") != package["version"]:
            raise ValueError("offline package name or version mismatch")
    node = os.path.join(directory, "node")
    version = subprocess.run([node, "--version"], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10, check=True)
    if version.stdout.strip() != b"v22.23.4":
        raise ValueError("offline Node version mismatch")
    return directory


class Hmr:
    def __init__(self, directory, nonce, port, source):
        program = os.path.join(directory, "owned-hmr.mjs")
        with open(program, "x", encoding="utf-8") as output:
            output.write(source)
        self.nonce = nonce
        self.messages = queue.Queue(maxsize=16)
        self.stderr = bytearray()
        self.process = subprocess.Popen([os.path.join(directory, "node"), program],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.worker = threading.Thread(target=self.read, daemon=True)
        self.errors = threading.Thread(target=self.read_errors, daemon=True)
        self.worker.start()
        self.errors.start()
        self.send({"nonce": nonce, "root": directory, "port": port})
        self.ready = self.next("ready")

    def read(self):
        try:
            while True:
                line = self.process.stdout.readline(8193)
                if not line:
                    self.messages.put(None, timeout=1)
                    return
                if len(line) > 8192:
                    raise ValueError("oversized HMR frame")
                self.messages.put(json.loads(line), timeout=1)
        except (ValueError, queue.Full):
            try:
                self.messages.put({"invalid": True}, timeout=1)
            except queue.Full:
                pass

    def read_errors(self):
        while True:
            block = self.process.stderr.read(4096)
            if not block:
                return
            self.stderr.extend(block[:max(0, 32768 - len(self.stderr))])

    def send(self, value):
        self.process.stdin.write(json.dumps(value).encode() + b"\n")
        self.process.stdin.flush()

    def next(self, stage):
        value = self.messages.get(timeout=30)
        if not isinstance(value, dict) or value.get("stage") != stage or value.get("nonce") != self.nonce:
            raise ValueError("HMR child contract failed")
        return value

    def update(self):
        self.send({"op": "update", "nonce": self.nonce})
        return self.next("updated")

    def close(self):
        self.send({"op": "stop", "nonce": self.nonce})
        self.process.stdin.close()
        code = self.process.wait(timeout=20)
        self.worker.join(timeout=5)
        self.errors.join(timeout=5)
        if code != 0 or self.worker.is_alive() or self.errors.is_alive():
            raise ValueError("HMR child did not close normally")
        return {"exit": code, "pid": self.process.pid, "stderr_sha256": hashlib.sha256(self.stderr).hexdigest()}
