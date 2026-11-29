"""Verify and atomically import only the locked official Windows WebRTC source tree."""

from __future__ import annotations

import json

from archive_workspace import owned_workspace
from windows_webrtc import configure


def main():
    previous, root, guard = owned_workspace()
    guard()
    configure()
    import import_official_webrtc
    import space_guard

    def combined(requested):
        if requested != root / "r/target/browser-engine":
            raise ValueError("Unexpected WebRTC import budget root")
        return guard()["task_bytes"]

    space_guard.directory_usage = combined
    work = root / "r/target/browser-engine/w"
    result = import_official_webrtc.main(["--platform", "windows-x64", "--work-dir", str(work),
                                         "--stage", str(work / "official-webrtc-import-w"), "--import"])
    report = {"import_exit": result, "git_revision_verified": False,
              "file_mode_policy": "Windows ordinary single-link files; archive executable metadata retained in the recorded tree digest",
              "root_source_files_changed": False, "space": guard()}
    (root / "windows-webrtc-import-state.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))
    return result


if __name__ == "__main__":
    raise SystemExit(main())
