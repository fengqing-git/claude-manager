"""Apply only freshly confirmed recipes, or one combined patch exported and verified on the Mac, to the pinned
Windows source with preserved patches and per-file hashes."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import re
import subprocess
import sys

from native_context import REVISION, context, file_hash, git, install_budget, verify_recipes
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space


RECIPE_PREFIXES = ("services/network/", "net/", "content/", "chrome/", "third_party/blink/")
# The full product set from scripts/browser/product_patch.py also reaches these src directories, never sub-repos.
COMBINED_PREFIXES = RECIPE_PREFIXES + ("base/", "components/embedder_support/",
                                      "components/enterprise/browser/controller/",
                                      "components/services/font_data/",
                                      "device/fido/win/", "media/", "services/device/", "ui/",
                                      "services/preferences/tracked/", "third_party/leveldatabase/src/db/")
# The complete product patch touched 413 files in November 2026; keep a bound above that.
COMBINED_LIMIT = 512


def inventory(data, prefixes=RECIPE_PREFIXES, limit=200):
    result = []
    for line in data.decode("utf-8").splitlines():
        if not line.startswith("+++ b/"):
            continue
        name = line[6:]
        path = Path(name)
        if (path.is_absolute() or path.drive or not re.fullmatch(r"[A-Za-z0-9_./+-]+", name)
                or ".." in path.parts or any(part.endswith(".") for part in path.parts)
                or not name.startswith(prefixes)
                or name in result):
            raise ValueError("Unsafe or repeated Windows native patch target")
        result.append(name)
    if not result or len(result) > limit:
        raise ValueError("Invalid Windows native patch inventory")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    chosen = parser.add_mutually_exclusive_group(required=True)
    chosen.add_argument("--recipes", type=Path)
    chosen.add_argument("--combined-patch", type=Path,
                        help="A combined patch under <root>\\native-input from build/export_bundle.py")
    parser.add_argument("--sha256", help="The combined patch's expected SHA-256")
    args = parser.parse_args()
    policy = SpacePolicy(budget_gib=args.budget_gib, headroom_gib=args.headroom_gib)
    previous, root, work, source, state, environment, guard = context(policy=policy)
    recipes = args.recipes
    combined = None
    if args.combined_patch is not None:
        combined = checked_path(args.combined_patch.parent) / args.combined_patch.name
        if (combined.parent != root / "native-input" or combined.is_symlink() or not combined.is_file()
                or not args.sha256
                or not re.fullmatch(r"[0-9a-f]{64}", args.sha256)
                or hashlib.sha256(combined.read_bytes()).hexdigest() != args.sha256):
            raise ValueError("The combined patch must sit in native-input and match its SHA-256")
        snapshot = {"combined_patch_sha256": args.sha256}
    else:
        snapshot = verify_recipes(previous, recipes)
    install_budget(previous, root, work.parent, guard)
    with preparation_lock(work.parent):
        require_space(work.parent, policy)
        if state.exists():
            raise ValueError("Preserve the existing native build state")
        if git(source, environment, "status", "--porcelain", "--untracked-files=no"):
            raise ValueError("The Windows main checkout contains tracked changes")
        state.mkdir()
        patches = state / "patches"
        patches.mkdir()
        report = {"owner": "claude-manager/windows-native-build-v1", "source_revision": REVISION,
                  "recipe_manifest": snapshot, "patches": [], "status": "generating",
                  "compile_status": "not_run", "native_tests": "not_run", "runtime_gate": "not_run",
                  "space_policy": {"budget_gib": policy.budget_gib,
                                   "headroom_gib": policy.headroom_gib, "margin_gib": policy.margin_gib}}
        receipt = state / "patch-receipt.json"
        atomic_json(receipt, report)
        try:
            if combined is not None:
                path = patches / "combined.patch"
                data = combined.read_bytes()
                path.write_bytes(data)
                report["patches"].append({"group": "combined", "path": str(path),
                    "sha256": hashlib.sha256(data).hexdigest(), "applied": False,
                    "files": [{"path": name, "before_sha256": file_hash(source / name)}
                              for name in inventory(data, COMBINED_PREFIXES, COMBINED_LIMIT)]})
                atomic_json(receipt, report)
            for group in () if combined is not None else ("network", "fingerprint", "bootstrap"):
                path = patches / (group + ".patch")
                arguments = [sys.executable, "-u", str(Path(__file__).resolve().with_name("tool_entry.py")),
                             "render-patch", "--group", group,
                             "--recipes", str(recipes), "--source", str(source), "--output", str(path)]
                result = subprocess.run(arguments, cwd=source, env=environment, capture_output=True, check=False)
                (patches / (group + ".generation.log")).write_bytes(result.stdout + result.stderr)
                if result.returncode:
                    raise RuntimeError("Native recipe generation failed; inspect the preserved group log")
                data = path.read_bytes()
                paths = inventory(data)
                report["patches"].append({"group": group, "path": str(path),
                    "sha256": hashlib.sha256(data).hexdigest(), "applied": False,
                    "files": [{"path": name, "before_sha256": file_hash(source / name)} for name in paths]})
                atomic_json(receipt, report)
            for item in report["patches"]:
                path = Path(item["path"])
                for arguments in (["apply", "--check", "--whitespace=error", str(path)],
                                  ["apply", "--whitespace=error", str(path)]):
                    git(source, environment, *arguments)
                item["applied"] = True
                for file in item["files"]:
                    file["after_sha256"] = file_hash(source / file["path"])
                atomic_json(receipt, report)
            report["status"] = "applied"
        except BaseException as error:
            report["status"] = "failed_preserved"
            report["error_type"] = type(error).__name__
            raise
        finally:
            try:
                report["space"] = guard()
            except (OSError, ValueError) as error:
                report["space_error"] = str(error)
                report["status"] = "failed_preserved"
            atomic_json(receipt, report)
    if report["status"] != "applied":
        raise RuntimeError("Native patches were not fully applied")
    print(str(receipt))


if __name__ == "__main__":
    main()
