"""Select only the locked WebRTC tree plus source controls from the official Windows archive."""

from __future__ import annotations

import hashlib
import json
from pathlib import PurePosixPath
import subprocess
import tarfile

from prepare_support import checked_path, read_json

RESERVED = {"con", "prn", "aux", "nul", *(f"{prefix}{number}" for prefix in ("com", "lpt")
            for number in [*range(1, 10), "¹", "²", "³"])}


def selected_name(text):
    path = PurePosixPath(text)
    if (not text or path.is_absolute() or str(path) != text or "\\" in text
            or any(ord(value) < 32 or value in ':<>"|?*' for value in text)
            or any(part in {"..", ".", ".git"} or part.endswith((".", " "))
                   or part.split(".", 1)[0].casefold() in RESERVED for part in path.parts)):
        raise ValueError("Unsafe selected source archive path")
    return path


def main():
    from archive_workspace import owned_workspace
    from pins import archive_rule

    previous, root, guard = owned_workspace()
    locked = archive_rule()
    version = locked["chromium_version"]
    expected_webrtc = locked["expected_git_revision"]
    work = root / "r/target/browser-engine/w"
    archive = work.parent / "source-archives" / locked["archive"]["filename"]
    receipt = read_json(archive.with_suffix(archive.suffix + ".json"))
    if (not receipt.get("download_complete") or receipt.get("version") != version
            or receipt.get("sha256") != locked["archive"]["sha256"]):
        raise ValueError("Complete exact locked Windows source archive required")
    digest = hashlib.sha256()
    with archive.open("rb") as incoming:
        for chunk in iter(lambda: incoming.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != locked["archive"]["sha256"]:
        raise ValueError("Official source archive changed after download")
    guard()
    stage = checked_path(work / "official-webrtc-import-w")
    stage.mkdir()
    tree = stage / "webrtc"
    tree.mkdir()
    controls = {}
    files = []
    seen = set()
    total = 0
    prefix = "chromium-" + version + "/"
    selected_prefix = prefix + "third_party/webrtc/"
    with tarfile.open(archive, "r|xz", stream=True) as package:
        for index, member in enumerate(package):
            if index > 4000000:
                raise ValueError("Source archive member count exceeded its bound")
            is_control = member.name in {prefix + "DEPS", prefix + "chrome/VERSION"}
            if not is_control and not member.name.startswith(selected_prefix):
                continue
            if member.isdir():
                continue
            if not member.isfile() or member.size > 256 * 1024 ** 2:
                raise ValueError("Selected source member must be bounded ordinary file data")
            relative = member.name[len(prefix):] if is_control else member.name[len(selected_prefix):]
            selected_name(relative)
            key = ("control:" if is_control else "tree:") + relative.casefold()
            if key in seen:
                raise ValueError("Case-insensitive duplicate source archive member")
            seen.add(key)
            incoming = package.extractfile(member)
            if incoming is None:
                raise ValueError("Selected source archive data missing")
            with incoming:
                data = incoming.read(member.size + 1)
            if len(data) != member.size:
                raise ValueError("Selected source archive member has a different size")
            sha = hashlib.sha256(data).hexdigest()
            if is_control:
                controls[relative] = sha
                expected = subprocess.check_output(["C:/Program Files/Git/cmd/git.exe", "--no-optional-locks",
                    "-C", str(work / "src"), "show", "HEAD:" + relative])
                if data != expected:
                    raise ValueError("Archive source controls differ from the exact pinned Git source")
                if relative == "DEPS" and expected_webrtc.encode() not in data:
                    raise ValueError("Main source DEPS lacks the expected WebRTC revision")
                continue
            destination = tree.joinpath(*PurePosixPath(relative).parts)
            checked_path(destination.parent).mkdir(parents=True, exist_ok=True)
            with destination.open("xb") as output:
                output.write(data)
            total += len(data)
            if total > 512 * 1024 ** 2 or len(files) > 100000:
                raise ValueError("Selected WebRTC source exceeds its bounds")
            files.append({"path": relative, "bytes": len(data), "executable": bool(member.mode & 0o111), "sha256": sha})
    if set(controls) != {"DEPS", "chrome/VERSION"} or len(files) < 1000:
        raise ValueError("Official source archive lacks its required controls or WebRTC tree")
    files.sort(key=lambda item: item["path"])
    tree_sha = hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    observed = {"selected_tree": {"files": len(files), "bytes": total, "sha256": tree_sha},
                "source_controls": controls}
    manifest = {"files": files, "tree_sha256": tree_sha, "source_archive_sha256": receipt["sha256"],
                "source_archive_url": receipt["url"], "source_archive_generation": receipt["generation"],
                "expected_webrtc_git_revision": expected_webrtc, "webrtc_files": len(files),
                "webrtc_bytes": total, "controls": controls, "git_revision_verified": False,
                "build_status": "not_run", "runtime_gate": "not_run"}
    (stage / "receipt.json").write_text(json.dumps(manifest, indent=2))
    matches = all(observed[key] == locked[key] for key in observed)
    report = {"observed": observed, "matches_archive_lock": matches, "stage": str(stage),
              "git_revision_verified": False, "space": guard()}
    (root / "webrtc-extraction-state.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))
    if not matches:
        raise ValueError("The extracted WebRTC tree differs from the archive lock")


if __name__ == "__main__":
    main()
