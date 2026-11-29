"""Enable Git long paths only in the freshly owned Chromium checkout."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess

from prepare_support import CHROMIUM, checked_path, read_json


def configure(root):
    root = checked_path(root)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign Windows core workspace")
    source = checked_path(root / "repository/target/browser-engine/windows-x64/src")
    metadata = checked_path(source / ".git")
    if not metadata.is_dir():
        return False
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    environment.update({"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
                        "GIT_TERMINAL_PROMPT": "0", "GIT_ALLOW_PROTOCOL": "https"})
    git = "C:/Program Files/Git/cmd/git.exe"
    def run(arguments):
        return subprocess.check_output([git, "-C", str(source), *arguments], env=environment,
                                       text=True, stderr=subprocess.PIPE).strip()
    if run(["config", "--local", "--get-all", "remote.origin.url"]) != CHROMIUM:
        raise ValueError("Only the newly owned official Chromium repository is allowed")
    run(["config", "--local", "core.longpaths", "true"])
    if run(["config", "--local", "--get", "core.longpaths"]) != "true":
        raise RuntimeError("Local Git long-path configuration did not apply")
    record = {"scope": "owned_chromium_repository_only", "core_longpaths": True,
              "system_registry_changed": False, "global_git_configuration_changed": False}
    (root / "git-longpaths.json").write_text(json.dumps(record, indent=2))
    return True


if __name__ == "__main__":
    root = Path(__file__).resolve().parent
    print(json.dumps({"configured": configure(root)}))
