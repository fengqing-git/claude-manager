"""Run one tool from the hash-verified package in the owned short Windows source root."""

import hashlib
import json
from pathlib import Path, PureWindowsPath
import runpy
import sys

TOOLS = {
    "source": "short_entry.py",
    "webrtc-archive": "webrtc_archive.py",
    "webrtc-extract": "webrtc_extract.py",
    "webrtc-import": "webrtc_import.py",
    "hooks": "source_hooks.py",
    "sdk": "portable_sdk.py",
    "toolchain": "toolchain_reverify.py",
    "activate": "activate_toolchain.py",
    "dispatcher": "build_dispatcher.py",
    "smoke": "gn_smoke.py",
    "native-apply": "native_apply.py",
    "native-delta": "native_delta.py",
    "render-patch": "render_native_patch.py",
    "native-run": "native_run.py",
    "native-export": "native_export.py",
    "native-revalidate": "native_revalidate.py",
    "dotfile": "default_script.py",
    "core-package": "core_package.py",
}


def verify_package(root):
    manifest = json.loads((root / "package-manifest.json").read_text(encoding="utf-8"))
    files = manifest["files"]
    if "r/scripts/browser/windows-build/tool_entry.py" not in files:
        raise ValueError("The tool entry is not part of the verified package")
    for relative, digest in files.items():
        name = PureWindowsPath(relative)
        if name.is_absolute() or name.drive or ".." in name.parts or not relative.startswith("r/scripts/browser/"):
            raise ValueError("Unsafe package member path")
        path = root / relative
        info = path.lstat()
        if (path.is_symlink() or getattr(info, "st_file_attributes", 0) & 0x400 or not path.is_file()
                or hashlib.sha256(path.read_bytes()).hexdigest() != digest):
            raise ValueError("Package bytes changed: " + relative)
    return len(files)


def main():
    here = Path(__file__).resolve().parent
    root = here.parents[3]
    if len(sys.argv) < 2 or sys.argv[1] not in TOOLS:
        raise SystemExit("Usage: tool_entry.py {" + ",".join(sorted(TOOLS)) + "} [arguments]")
    count = verify_package(root)
    runtime = Path(sys.executable).resolve().parent
    kept = [entry for entry in sys.path if entry and Path(entry).resolve().is_relative_to(runtime)]
    sys.path[:] = [str(here), str(here.parent), *kept]
    selected = here / TOOLS[sys.argv[1]]
    print(json.dumps({"tool": sys.argv[1], "package_files_verified": count}), flush=True)
    sys.argv = [str(selected), *sys.argv[2:]]
    runpy.run_path(str(selected), run_name="__main__")


if __name__ == "__main__":
    main()
