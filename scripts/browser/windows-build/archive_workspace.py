"""Locate the owned short source root and its toolchain root, with one combined fresh-stat budget."""

from __future__ import annotations

from pathlib import Path
import re

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, space_snapshot
from external_budget import runtime_roots
from windows_space import directory_usage

OWNER = "claude-manager/windows-core-gate-v1"


def workspace_roots():
    root = checked_path(Path(__file__).resolve().parents[4])
    marker = read_json(root / ".cm-browser-core-gate.json")
    run_id = marker.get("source_run_id", "")
    if (marker.get("owner") != OWNER or not re.fullmatch(r"[0-9a-f]{32}", run_id)
            or root != Path("D:/cmcg-" + run_id[:16]) or marker.get("run_id") != root.name
            or Path(marker.get("previous_root", "")) != Path("D:/cm-browser-core-gate") / run_id):
        raise ValueError("Foreign Windows short source workspace")
    previous = checked_path(Path(marker["previous_root"]))
    toolchain = read_json(previous / ".cm-browser-core-gate.json")
    if toolchain.get("owner") != OWNER or toolchain.get("run_id") != previous.name:
        raise ValueError("Foreign Windows toolchain workspace")
    return previous, root


def combined_usage(previous, root):
    roots = [previous, root, *runtime_roots(previous)]
    return sum(directory_usage(path, allow_internal_leaf_links=True) for path in roots)


def owned_workspace(policy=None):
    policy = policy or SpacePolicy()
    previous, root = workspace_roots()

    def guard():
        result = space_snapshot(root, policy, used_bytes=combined_usage(previous, root))
        if not result["can_prepare"]:
            raise ValueError("Combined Windows source budget refused")
        return result

    return previous, root, guard
