"""Download pinned official Rust components; copy only ordinary bin/lib members."""

from __future__ import annotations

import hashlib
from pathlib import PurePosixPath
import re
import shutil
import subprocess
import tarfile
import tomllib
import urllib.request

from harness_context import LOG_RESERVE, RUST_CAP, TARGET_CAP, architecture, budget, digest, owned, record
from harness_environment import child_environment
from source_unpack import safe_name

MANIFEST_URL = "https://static.rust-lang.org/dist/channel-rust-1.99.0.toml"
MANIFEST_SHA = "ce6dddc886364f8d786514771212cebe9b731ba82d6b859951c6b0ccc516b6a2"
PINS = {
    "rustc": "20fed82e629c1ed145f9e9bdee9aad65e790d4237a49bcfc61221eda69e35b14",
    "cargo": "6201b8dcea8cc55ccfa12e842adf1b2c2aa96490a6cb4f129bf03f2df08c80c9",
    "rust-std": "adadeafff137a7610884696912b853d4de259c4299ab035b66661e2e0f923ff0",
    "rustfmt-preview": "6aa039ed3de3bb9cc46ea7412d16463c700f4a31c3a1849ce818e84cd350ec81",
    "clippy-preview": "b1b94d7d7717f42727eec41e70952100d865d25ebb7b1dd08041f6971237cfa9",
}


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


def opener():
    return urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


def download(url, path, expected, bound, guard, root):
    if not url.startswith("https://static.rust-lang.org/dist/") or "?" in url or "#" in url:
        raise ValueError("Only the pinned official distribution host is allowed")
    budget(guard, root, bound, RUST_CAP + TARGET_CAP + LOG_RESERVE)
    checksum, count = hashlib.sha256(), 0
    request = urllib.request.Request(url, headers={"User-Agent": "cm-browser-windows-harness/1"})
    with opener().open(request, timeout=30) as incoming, path.open("xb") as outgoing:
        if incoming.status != 200 or incoming.geturl() != url:
            raise ValueError("Official Rust download redirected or failed")
        while block := incoming.read(1024 * 1024):
            count += len(block)
            if count > bound:
                raise ValueError("Official Rust download exceeded its bound")
            outgoing.write(block)
            checksum.update(block)
        outgoing.flush()
    if checksum.hexdigest() != expected:
        raise ValueError("Official Rust download hash differs")
    return count


def selected_members(archive, package):
    basename = {"rustfmt-preview": "rustfmt", "clippy-preview": "clippy"}.get(package, package)
    prefix = basename + "-1.99.0-x86_64-pc-windows-msvc"
    component = "rust-std-x86_64-pc-windows-msvc" if package == "rust-std" else package
    selected, seen, total, count, declared = [], set(), 0, 0, 0
    with tarfile.open(archive, "r:xz") as source:
        for item in source:
            count += 1
            declared += item.size
            if count > 20000 or declared > 2 * 1024**3 or item.size < 0:
                raise ValueError("Official Rust tar exceeds its member or declared-byte bound")
            name = PurePosixPath(item.name)
            if (not safe_name(item.name) or item.name != name.as_posix() or
                    not name.parts or name.parts[0] != prefix or not (item.isfile() or item.isdir())):
                raise ValueError("Unsafe official Rust archive member")
            if not item.isfile() or len(name.parts) < 4 or name.parts[1] != component or name.parts[2] not in {"bin", "lib"}:
                continue
            relative = PurePosixPath(*name.parts[2:]).as_posix()
            if relative.casefold() in seen or not 0 <= item.size <= 512 * 1024**2:
                raise ValueError("Aliased or oversized Rust archive member")
            seen.add(relative.casefold())
            total += item.size
            if total > RUST_CAP:
                raise ValueError("Official Rust component exceeds its extraction reserve")
            selected.append({"member": item.name, "path": relative, "bytes": item.size})
    if not selected:
        raise ValueError("Official Rust component contains no allowed bin/lib members")
    return selected


def extract(archive, rows, root):
    selected = {row["member"]: row for row in rows}
    copied = []
    with tarfile.open(archive, "r:xz") as source:
        for item in source:
            row = selected.get(item.name)
            if row is None:
                continue
            path = root / "rust" / row["path"]
            path.parent.mkdir(parents=True, exist_ok=True)
            with source.extractfile(item) as incoming, path.open("xb") as outgoing:
                shutil.copyfileobj(incoming, outgoing, 1024 * 1024)
            if path.stat().st_size != row["bytes"] or path.stat().st_nlink != 1:
                raise ValueError("Rust physical extraction differs")
            copied.append({**row, "sha256": digest(path)})
    return copied


def main():
    root, guard = owned()
    result = {"kind": "official_portable_rust_1_99", "passed": False, "components": [],
              "architecture": architecture(), "installer_executed": False, "global_environment_changed": False,
              "browser_runtime_gate": "not_run", "production_runtime_gate": "not_passed"}
    try:
        result["space_before"] = budget(guard, root, 200 * 1024**2, RUST_CAP + TARGET_CAP + LOG_RESERVE)
        manifest = root / "downloads/channel-rust-1.99.0.toml"
        download(MANIFEST_URL, manifest, MANIFEST_SHA, 2 * 1024**2, guard, root)
        values = tomllib.loads(manifest.read_text())
        if values["date"] != "2026-10-01":
            raise ValueError("Official Rust release date differs")
        total = 0
        for package, expected in PINS.items():
            data = values["pkg"][package]["target"]["x86_64-pc-windows-msvc"]
            basename = {"rustfmt-preview": "rustfmt", "clippy-preview": "clippy"}.get(package, package)
            filename = basename + "-1.99.0-x86_64-pc-windows-msvc.tar.xz"
            url = "https://static.rust-lang.org/dist/2026-10-01/" + filename
            if data.get("available") is not True or data["xz_hash"] != expected or data["xz_url"] != url:
                raise ValueError("Official Rust component manifest differs")
            archive = root / "downloads" / filename
            count = download(url, archive, expected, 128 * 1024**2, guard, root)
            rows = selected_members(archive, package)
            size = sum(row["bytes"] for row in rows)
            total += size
            if total > RUST_CAP:
                raise ValueError("Combined official Rust extraction exceeds its reserve")
            budget(guard, root, size, RUST_CAP - total + TARGET_CAP + LOG_RESERVE)
            files = extract(archive, rows, root)
            result["components"].append({"package": package, "url": url, "sha256": expected,
                                          "download_bytes": count, "extracted_bytes": size, "files": files})
        versions = {}
        for program in ("rustc", "cargo", "rustfmt", "clippy-driver"):
            executable = root / "rust/bin" / (program + ".exe")
            output = subprocess.run([str(executable), "--version"], env=child_environment(root),
                                    capture_output=True, text=True, timeout=20, check=True)
            versions[program] = output.stdout.strip()
        if not versions["rustc"].startswith("rustc 1.99.0 ") or not versions["cargo"].startswith("cargo 1.99.0 "):
            raise ValueError("Actual installed compiler or Cargo is not stable 1.99.0")
        result.update({"passed": True, "versions": versions, "manifest_sha256": MANIFEST_SHA,
                       "extracted_bytes": total, "space_after": guard()})
    except Exception as error:
        result["error"] = {"type": type(error).__name__}
        raise
    finally:
        path = record(root, "toolchain", result)
        print(str(path), flush=True)


if __name__ == "__main__":
    main()
