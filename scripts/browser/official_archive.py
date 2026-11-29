"""Verify the single approved source-distribution substitution without Git claims."""

import base64
import hashlib
import json
import os
import re
import stat
import subprocess
from pathlib import Path, PurePosixPath

from prepare_support import PreparationError, checked_path, git_output, read_json

HERE = Path(__file__).resolve().parent
IMPORT_RECEIPT = "official-webrtc-import.json"
OWNER = "claude-manager/official-webrtc-import-v1"
DEPENDENCY = "src/third_party/webrtc"


def rule_for(lock, platform):
    path = HERE / "archive-lock.json"
    archive_lock = read_json(path)
    if archive_lock.get("schema_version") != 1:
        raise PreparationError("Unsupported official archive lock")
    rule = archive_lock.get("imports", {}).get(platform)
    if not isinstance(rule, dict):
        raise PreparationError("No source-distribution substitution is approved for this platform")
    target = lock["platforms"][platform]
    archive = rule.get("archive", {})
    filename = "chromium-" + target["version"] + ".tar.xz"
    generation = archive.get("generation", "")
    expected_url = "https://commondatastorage.googleapis.com/chromium-browser-official/" + filename + "?generation=" + generation
    if rule.get("source_revision") != target["revision"] or rule.get("chromium_version") != target["version"] or rule.get("dependency_path") != DEPENDENCY:
        raise PreparationError("The approved archive differs from the locked source platform")
    if archive.get("filename") != filename or archive.get("url") != expected_url or not re.fullmatch(r"[0-9]+", generation):
        raise PreparationError("Only the exact official versioned source object is allowed")
    for value in (archive.get("sha256", ""), rule.get("selected_tree", {}).get("sha256", ""), rule.get("expected_git_revision", "")):
        if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", value):
            raise PreparationError("Invalid official archive digest or expected revision")
    return rule, hashlib.sha256(path.read_bytes()).hexdigest()


def identity(path):
    data = path.lstat()
    if stat.S_ISLNK(data.st_mode) or getattr(data, "st_file_attributes", 0) & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400):
        raise PreparationError("Links and reparse points are not approved import data")
    return data


def file_identity(path):
    checked_path(path.parent)
    data = identity(path)
    if not stat.S_ISREG(data.st_mode) or data.st_nlink != 1:
        raise PreparationError("Import files must be ordinary, single-link files")
    return (data.st_dev, data.st_ino, data.st_size, data.st_mtime_ns, data.st_ctime_ns)


def sha256_file(path):
    before = file_identity(path)
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    if file_identity(path) != before:
        raise PreparationError("Import data changed during verification")
    return digest.hexdigest()


def verify_archive(root, rule):
    expected = rule["archive"]
    path = root / "source-archives" / expected["filename"]
    before = file_identity(path)
    if before[2] != expected["bytes"]:
        raise PreparationError("Official source archive size differs from the lock")
    receipt = read_json(path.with_suffix(path.suffix + ".json"))
    for key in ("url", "generation", "bytes", "md5_base64", "sha256"):
        if receipt.get(key) != expected[key]:
            raise PreparationError("Official archive receipt differs from the source object lock")
    if receipt.get("version") != rule["chromium_version"] or receipt.get("git_revision_expected") != rule["source_revision"]:
        raise PreparationError("Official archive receipt belongs to another source version")
    sha = hashlib.sha256()
    md5 = hashlib.md5(usedforsecurity=False)
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
            md5.update(chunk)
    if file_identity(path) != before or sha.hexdigest() != expected["sha256"] or base64.b64encode(md5.digest()).decode("ascii") != expected["md5_base64"]:
        raise PreparationError("Official archive content differs from the locked SHA-256/MD5")
    return path


def relative_path(text):
    if not isinstance(text, str):
        raise PreparationError("Import member paths must be strings")
    path = PurePosixPath(text)
    if not text or path.is_absolute() or any(part in {"..", ".git"} for part in path.parts) or "\\" in text or ":" in text or str(path) != text or any(ord(character) < 32 or ord(character) == 127 for character in text):
        raise PreparationError("Unsafe selected source member path")
    return path


def load_manifest(path, rule):
    information = file_identity(path)
    if information[2] > 4 * 1024 * 1024:
        raise PreparationError("The selected source manifest exceeds its size limit")
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(manifest, dict):
        raise PreparationError("The selected source manifest must be an object")
    files = manifest.get("files")
    expected = rule["selected_tree"]
    if not isinstance(files, list) or len(files) != expected["files"] or len(files) > 100000:
        raise PreparationError("Selected source member count differs from the lock")
    names = []
    total = 0
    for entry in files:
        if not isinstance(entry, dict) or set(entry) != {"path", "bytes", "executable", "sha256"}:
            raise PreparationError("Invalid selected source manifest record")
        relative_path(entry["path"])
        if type(entry["bytes"]) is not int or not 0 <= entry["bytes"] <= 256 * 1024 * 1024 or type(entry["executable"]) is not bool or not isinstance(entry["sha256"], str) or not re.fullmatch(r"[0-9a-f]{64}", entry["sha256"]):
            raise PreparationError("Invalid selected source size, mode or digest")
        names.append(entry["path"])
        total += entry["bytes"]
    digest = hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":")).encode("utf-8")).hexdigest()
    if names != sorted(names) or len(set(names)) != len(names) or total != expected["bytes"] or digest != expected["sha256"] or manifest.get("tree_sha256") != digest:
        raise PreparationError("Selected source tree manifest differs from the locked tree")
    for key, value in {
        "source_archive_sha256": rule["archive"]["sha256"],
        "source_archive_url": rule["archive"]["url"],
        "source_archive_generation": rule["archive"]["generation"],
        "expected_webrtc_git_revision": rule["expected_git_revision"],
        "webrtc_files": expected["files"], "webrtc_bytes": expected["bytes"],
        "controls": rule["source_controls"], "git_revision_verified": False,
        "build_status": "not_run", "runtime_gate": "not_run",
    }.items():
        if manifest.get(key) != value:
            raise PreparationError("Selected source provenance differs from the approved archive")
    if manifest.get("git_revision_verified") is not False:
        raise PreparationError("Archive sources cannot claim leaf Git revision verification")
    return manifest


def verify_tree(tree, manifest, rule):
    checked_path(tree)
    if not tree.is_dir():
        raise PreparationError("Selected source tree is missing")
    expected = {entry["path"]: entry for entry in manifest["files"]}
    seen = set()
    for directory, names, files in os.walk(tree, followlinks=False):
        for name in names:
            information = identity(Path(directory) / name)
            if not stat.S_ISDIR(information.st_mode) or name == ".git":
                raise PreparationError("Unexpected linked or Git directory inside selected sources")
        for name in files:
            path = Path(directory) / name
            relative = path.relative_to(tree).as_posix()
            entry = expected.get(relative)
            if entry is None:
                raise PreparationError("Unexpected file inside selected source tree")
            information = identity(path)
            if not stat.S_ISREG(information.st_mode) or information.st_nlink != 1 or information.st_size != entry["bytes"] or bool(information.st_mode & 0o111) != entry["executable"]:
                raise PreparationError("Selected source member type, size or mode differs")
            if sha256_file(path) != entry["sha256"]:
                raise PreparationError("Selected source member content differs from its manifest")
            seen.add(relative)
    if seen != set(expected) or len(seen) != rule["selected_tree"]["files"]:
        raise PreparationError("Selected source tree is incomplete")


def verify_controls(source, manifest, rule, git, environment):
    if git_output(git, source, ["rev-parse", "HEAD"], environment) != rule["source_revision"]:
        raise PreparationError("Main source revision differs from the official archive lock")
    for name, expected in rule["source_controls"].items():
        payload = subprocess.check_output([git, "show", "HEAD:" + name], cwd=source, env=environment)
        if hashlib.sha256(payload).hexdigest() != expected or manifest["controls"].get(name) != expected:
            raise PreparationError("Archive DEPS/VERSION do not match the pinned Git source")


def verify_active_override(work, lock, platform, git, environment):
    receipt_path = work / IMPORT_RECEIPT
    if not receipt_path.exists() and not receipt_path.is_symlink():
        return None
    receipt = read_json(receipt_path)
    rule, archive_lock_hash = rule_for(lock, platform)
    main_hash = hashlib.sha256((HERE / "source-lock.json").read_bytes()).hexdigest()
    expected = {"owner": OWNER, "state": "complete", "platform": platform,
                "source_lock_sha256": main_hash, "archive_lock_sha256": archive_lock_hash,
                "source_revision": rule["source_revision"], "dependency_path": DEPENDENCY,
                "archive_sha256": rule["archive"]["sha256"],
                "tree_sha256": rule["selected_tree"]["sha256"],
                "git_revision_verified": False, "build_status": "not_run", "runtime_gate": "not_run"}
    if any(receipt.get(key) != value for key, value in expected.items()):
        raise PreparationError("The source-distribution import is incomplete or conflicts with its lock")
    if receipt.get("git_revision_verified") is not False:
        raise PreparationError("Archive sources cannot claim leaf Git revision verification")
    backup = work.joinpath(*relative_path(receipt.get("preserved_path")).parts)
    if backup.parent != work / "preserved-source-checkouts" or not backup.name.startswith("webrtc-"):
        raise PreparationError("The preserved checkout is outside its owned directory")
    saved = identity(checked_path(backup))
    if receipt.get("preserved_identity") != {"device": saved.st_dev, "inode": saved.st_ino}:
        raise PreparationError("The preserved failed checkout identity changed")
    manifest_path = work.joinpath(*relative_path(receipt.get("tree_receipt")).parts)
    if manifest_path.parent.parent != work or not manifest_path.parent.name.startswith("official-webrtc-import-") or manifest_path.name != "receipt.json":
        raise PreparationError("The import manifest is outside its isolated stage")
    manifest = load_manifest(manifest_path, rule)
    verify_archive(work.parent, rule)
    verify_controls(work / "src", manifest, rule, git, environment)
    verify_tree(work / DEPENDENCY, manifest, rule)
    return {"dependency_path": DEPENDENCY, "archive_url": rule["archive"]["url"],
            "archive_sha256": rule["archive"]["sha256"], "tree_sha256": rule["selected_tree"]["sha256"],
            "expected_git_revision": rule["expected_git_revision"], "git_revision_verified": False,
            "origin": "official-versioned-source-distribution", "build_status": "not_run", "runtime_gate": "not_run"}
