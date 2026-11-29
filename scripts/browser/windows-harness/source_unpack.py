"""Extract only the hashed source/vendor allowlist into the new Rust task."""

import hashlib
import json
from pathlib import PurePosixPath
import stat
import zipfile

from harness_context import RUST_CAP, budget, digest, owned, read_json, record


def allowed_source(name):
    path = PurePosixPath(name)
    if name in {"Cargo.toml", "rust-toolchain.toml", "clippy.toml"}:
        return True
    if name in {"spikes/browser/" + tail for tail in ("Cargo.toml", "Cargo.lock", "clippy.toml")}:
        return True
    if name.startswith(("spikes/browser/src/", "spikes/browser/tests/")):
        return path.suffix == ".rs"
    for crate in ("cm-netstack", "cm-platform", "cm-model"):
        prefix = "crates/" + crate + "/"
        if name in {prefix + "Cargo.toml", prefix + "clippy.toml"}:
            return True
        if name.startswith(prefix + "src/"):
            return path.suffix == ".rs"
    return False


def safe_name(name):
    path = PurePosixPath(name)
    reserved = {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"}
    reserved.update(prefix + number for prefix in ("COM", "LPT") for number in "123456789¹²³")
    if (not isinstance(name, str) or path.is_absolute() or name != path.as_posix() or ".." in path.parts or
            "\\" in name or ":" in name or any(ord(char) < 32 or char in '<>"|?*' for char in name)):
        return False
    return bool(path.parts) and all(not part.endswith((".", " ")) and
                                   part.split(".", 1)[0].upper() not in reserved for part in path.parts)


def rows(manifest):
    if manifest.get("owner") != "claude-manager/windows-rust-harness-payload-v1":
        raise ValueError("Foreign Rust source payload")
    result, folded, total = {}, set(), 0
    for row in manifest["files"]:
        name = row["path"]
        path = PurePosixPath(name)
        if (not safe_name(name) or
                name.casefold() in folded or type(row["bytes"]) is not int or not 0 <= row["bytes"] <= 256 * 1024**2):
            raise ValueError("Unsafe source/vendor payload path")
        if not ((row["role"] == "source" and allowed_source(name)) or
                (row["role"] == "vendor" and name.startswith("vendor/")) or
                (row["role"] == "generated" and name == ".cargo/config.toml")):
            raise ValueError("Source/vendor member is outside its allowlist")
        folded.add(name.casefold())
        total += row["bytes"]
        result[name] = row
        if len(result) > 30000 or total > 1024**3:
            raise ValueError("Source/vendor payload exceeds its bound")
    if len(result) != manifest["file_count"] or total != manifest["bytes"]:
        raise ValueError("Source/vendor payload totals differ")
    return result, total


def main():
    root, guard = owned()
    result = {"kind": "strict_source_vendor_unpack", "passed": False, "browser_runtime_gate": "not_run"}
    try:
        manifest = read_json(root / "payload-manifest.json")
        if manifest["run_id"] != root.name:
            raise ValueError("Source payload belongs to another task")
        expected, total = rows(manifest)
        result["space_before"] = budget(guard, root, total + RUST_CAP)
        destination = root / "source"
        destination.mkdir()
        seen = set()
        with zipfile.ZipFile(root / "source.zip") as archive:
            if len(archive.infolist()) != len(expected):
                raise ValueError("Source archive inventory differs from its manifest")
            for entry in archive.infolist():
                row = expected.get(entry.filename)
                if (row is None or entry.filename in seen or entry.is_dir() or
                        stat.S_ISLNK(entry.external_attr >> 16) or entry.file_size != row["bytes"]):
                    raise ValueError("Unexpected source archive member")
                seen.add(entry.filename)
                path = destination / row["path"]
                path.parent.mkdir(parents=True, exist_ok=True)
                checksum, count = hashlib.sha256(), 0
                with archive.open(entry) as incoming, path.open("xb") as outgoing:
                    while block := incoming.read(1024 * 1024):
                        count += len(block)
                        if count > row["bytes"]:
                            raise ValueError("Source member grew during extraction")
                        checksum.update(block)
                        outgoing.write(block)
                if count != row["bytes"] or checksum.hexdigest() != row["sha256"] or path.stat().st_nlink != 1:
                    raise ValueError("Source/vendor member bytes differ")
        result.update({"passed": True, "file_count": len(seen), "bytes": total,
                       "payload_manifest_sha256": digest(root / "payload-manifest.json"), "space_after": guard()})
    except Exception as error:
        result["error"] = {"type": type(error).__name__}
        raise
    finally:
        print(str(record(root, "source-unpack", result)), flush=True)


if __name__ == "__main__":
    main()
