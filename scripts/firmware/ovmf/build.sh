#!/bin/bash
# Builds the Windows OVMF firmware (edk2-x86_64-code.fd) from pinned sources with QEMU's own
# edk2 build configuration plus this folder's patches. Run it in a disposable x86_64 Debian or
# Ubuntu Linux with: build-essential uuid-dev nasm acpica-tools python3 git ca-certificates.
#
#   scripts/firmware/ovmf/build.sh <work dir> <output dir>
#
# The output dir receives edk2-x86_64-code.fd, its license notices and receipt.json.
set -euo pipefail

recipe="$(cd "$(dirname "$0")" && pwd -P)"
work=$1
out=$2
lock="$recipe/source-lock.json"
field() { python3 -c 'import json,sys; v=json.load(open(sys.argv[1])); [v:=v[k] for k in sys.argv[2:]]; print(v)' "$lock" "$@"; }

if [[ -e $out ]]; then
    echo "Preserve the existing output: $out" >&2
    exit 2
fi
mkdir -p "$work" "$out"
cd "$work"

edk2_commit=$(field edk2 commit)
qemu_commit=$(field qemu commit)

# edk2 at the pinned commit.
if [[ ! -d edk2/.git ]]; then
    git init -q edk2
    git -C edk2 remote add origin "$(field edk2 repository)"
    git -C edk2 fetch -q --depth 1 origin "$edk2_commit"
    git -C edk2 checkout -q --detach FETCH_HEAD
fi
[[ $(git -C edk2 rev-parse HEAD) == "$edk2_commit" ]] || { echo "edk2 is not at $edk2_commit" >&2; exit 1; }
git -C edk2 diff --quiet --ignore-submodules=all || { echo "edk2 has local changes; use a fresh work dir" >&2; exit 1; }

# Every submodule edk2 records, at its recorded commit, except the ones the lock skips.
python3 - "$lock" "$work/edk2" <<'PY'
import json, subprocess, sys
lock = json.load(open(sys.argv[1]))["edk2"]
tree = sys.argv[2]
listed = subprocess.run(["git", "-C", tree, "ls-files", "-s"], check=True, capture_output=True, text=True).stdout
gitlinks = {line.split()[3]: line.split()[1] for line in listed.splitlines() if line.startswith("160000 ")}
expected = dict(lock["submodules"])
skipped = set(lock["skipped_submodules"])
if set(gitlinks) - skipped != set(expected) or any(gitlinks[p] != c for p, c in expected.items()):
    raise SystemExit("edk2's submodule commits differ from source-lock.json")
for path, commit in sorted(expected.items()):
    def git(*args, check=True):
        return subprocess.run(["git", "-C", f"{tree}/{path}", *args], check=check, capture_output=True, text=True)
    if subprocess.run(["test", "-e", f"{tree}/{path}/.git"]).returncode != 0:
        subprocess.run(["git", "-C", tree, "submodule", "update", "-q", "--init", "--depth", "1", "--", path], check=False)
    if git("rev-parse", "HEAD", check=False).stdout.strip() != commit:
        git("fetch", "-q", "--depth", "1", "origin", commit)
        git("checkout", "-q", "--detach", commit)
    if git("rev-parse", "HEAD").stdout.strip() != commit:
        raise SystemExit(f"{path} is not at {commit}")
print(f"{len(expected)} submodules pinned")
PY

# QEMU's build helper and configuration at the commit that built the stock binaries.
if [[ ! -d qemu/.git ]]; then
    git init -q qemu
    git -C qemu remote add origin "$(field qemu repository)"
    git -C qemu fetch -q --depth 1 --filter=blob:none origin "$qemu_commit"
fi
mkdir -p roms pc-bios
for name in edk2-build.py edk2-build.config; do
    git -C qemu show "$qemu_commit:roms/$name" > "roms/$name"
    [[ $(git hash-object "roms/$name") == $(field qemu files "roms/$name" git_blob) ]] || { echo "roms/$name differs" >&2; exit 1; }
    [[ $(sha256sum "roms/$name" | cut -d' ' -f1) == $(field qemu files "roms/$name" sha256) ]] || { echo "roms/$name differs" >&2; exit 1; }
done
ln -sfn ../edk2 roms/edk2

# The patches, by hash, in name order.
for patch in "$recipe"/patches/*.patch; do
    name=$(basename "$patch")
    [[ $(sha256sum "$patch" | cut -d' ' -f1) == $(field patches "$name") ]] || { echo "$name differs from the lock" >&2; exit 1; }
    git -C edk2 apply --check "$patch"
    git -C edk2 apply "$patch"
done

export PYTHON_COMMAND=python3
make -s -C edk2/BaseTools/Source/C -j"$(nproc)" > basetools.log 2>&1 || { tail -40 basetools.log >&2; exit 1; }
rm -f pc-bios/edk2-x86_64-code.fd
(cd roms && python3 edk2-build.py --config edk2-build.config --core edk2 -j "$(nproc)" \
    -m "$(field qemu build match)" -x "$(field qemu build exclude)" \
    --version-override "$(field qemu build version_override)" \
    --release-date "$(field edk2 release_date)") > build.log 2>&1 || { tail -60 build.log >&2; exit 1; }

code=pc-bios/edk2-x86_64-code.fd
vars=$(ls roms/Build/OvmfX64/*/FV/OVMF_VARS.fd)
# Same flash layout as the stock firmware: same code size and an identical variable store template.
[[ $(stat -c %s "$code") == $(field qemu stock_outputs edk2-x86_64-code.fd size) ]] || { echo "code size differs from the stock firmware" >&2; exit 1; }
[[ $(sha256sum "$vars" | cut -d' ' -f1) == $(field qemu stock_outputs edk2-i386-vars.fd sha256) ]] || { echo "variable store template differs from the stock firmware" >&2; exit 1; }

cp "$code" "$out/edk2-x86_64-code.fd"
{
    echo "Claude Manager OVMF firmware: edk2 $(field edk2 tag) ($edk2_commit) with the patches in"
    echo "scripts/firmware/ovmf/patches, built with QEMU's roms/edk2-build.config ($qemu_commit)."
    for notice in edk2/License.txt edk2/License-History.txt \
        edk2/CryptoPkg/Library/OpensslLib/openssl/LICENSE.txt \
        edk2/CryptoPkg/Library/MbedTlsLib/mbedtls/LICENSE \
        edk2/MdeModulePkg/Library/BrotliCustomDecompressLib/brotli/LICENSE \
        edk2/MdeModulePkg/Universal/RegularExpressionDxe/oniguruma/COPYING \
        edk2/MdePkg/Library/BaseFdtLib/libfdt/BSD-2-Clause \
        edk2/MdePkg/Library/MipiSysTLib/mipisyst/LICENSE; do
        [[ -f $notice ]] || continue
        printf '\n\n===== %s =====\n\n' "${notice#edk2/}"
        cat "$notice"
    done
} > "$out/edk2-x86_64-code.fd.licenses.txt"

python3 - "$lock" "$work" "$out" "$vars" <<'PY'
import hashlib, json, platform, subprocess, sys
from datetime import datetime, timezone
from pathlib import Path
lock, work, out, vars_path = json.load(open(sys.argv[1])), Path(sys.argv[2]), Path(sys.argv[3]), Path(sys.argv[4])
def sha(path): return hashlib.sha256(Path(path).read_bytes()).hexdigest()
def first_line(*command):
    try: return subprocess.run(command, capture_output=True, text=True).stdout.splitlines()[0]
    except Exception as error: return f"unavailable: {error}"
os_release = dict(line.split("=", 1) for line in Path("/etc/os-release").read_text().splitlines() if "=" in line)
receipt = {
    "edk2": {"commit": lock["edk2"]["commit"], "submodules": lock["edk2"]["submodules"]},
    "qemu": {"commit": lock["qemu"]["commit"], "files": lock["qemu"]["files"], "build": lock["qemu"]["build"]},
    "patches": lock["patches"],
    "toolchain": {"os": os_release.get("PRETTY_NAME", "").strip('"'), "machine": platform.machine(),
                  "gcc": first_line("gcc", "--version"), "nasm": first_line("nasm", "-v"),
                  "iasl": next((l for l in subprocess.run(["iasl", "-v"], capture_output=True, text=True).stdout.splitlines() if "version" in l.lower()), ""),
                  "python": platform.python_version()},
    "outputs": {
        "edk2-x86_64-code.fd": {"size": (out / "edk2-x86_64-code.fd").stat().st_size, "sha256": sha(out / "edk2-x86_64-code.fd")},
        "edk2-x86_64-code.fd.licenses.txt": {"sha256": sha(out / "edk2-x86_64-code.fd.licenses.txt")},
        "OVMF_VARS.fd (not shipped)": {"size": vars_path.stat().st_size, "sha256": sha(vars_path)},
    },
    "built_at": datetime.now(timezone.utc).isoformat(),
}
(out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
print(json.dumps(receipt["outputs"], indent=2))
PY
