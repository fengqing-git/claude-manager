#!/usr/bin/env bash
# Makes the update patch from one release's app to another's and checks it exactly as release.sh
# does (scripts/release/patches.sh, docs/release.md 〈增量更新〉): from two macOS zips, or two
# Windows setup programs (the patch is then a setup program too). Needs no key and does not touch
# GitHub. CM_RELEASE_FAKE_ARTIFACTS=1: stand-in macOS apps, whose signing certificate is not
# checked.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=make-patch.sh
target_dir="${CARGO_TARGET_DIR:-$root/target}"
dry_run=0

# shellcheck source=scripts/release/lib.sh
source "$root/scripts/release/lib.sh"
# shellcheck source=scripts/release/patches.sh
source "$root/scripts/release/patches.sh"

if [[ $# -ne 6 ]]; then
    say "Usage: scripts/release/make-patch.sh <platform> <from> <to> <old artifact> <new artifact> <out dir>"
    exit 2
fi
platform=$1 from=$2 version=$3 old_artifact=$4 new_artifact=$5 out_dir=$6

[[ $(uname -s) == Darwin ]] || die "patches are made on the Mac"
need python3
name="$(py patch-name "$version" "$platform" "$from")"
for artifact in "$old_artifact" "$new_artifact"; do
    [[ -f $artifact ]] || die "no file at $artifact"
done
[[ -d $out_dir ]] || die "no folder at $out_dir"
mac_signer_sha1=""
if [[ $platform == macos-arm64 ]]; then
    for tool in ditto codesign plutil xattr; do need "$tool"; done
    # The certificate release.sh signs macOS releases with.
    mac_signer_sha1="$(sed -n -E 's/^mac_signer_sha1="([0-9a-f]{40})"$/\1/p' "$root/release.sh")"
    [[ -n $mac_signer_sha1 ]] || die "could not find mac_signer_sha1 in release.sh"
fi
fake=0
if [[ ${CM_RELEASE_FAKE_ARTIFACTS:-} == 1 ]]; then
    fake=1
    say "note: the apps are stand-ins; their signing certificate is not checked"
fi

trap patch_cleanup EXIT
patch_begin
build_patch_tool
[[ $platform != windows-x64 ]] || build_windows_patch_tool
make_patch "$platform" "$from" "$old_artifact" "$new_artifact" "$out_dir/$name"
patch_cleanup
read -r size digest <<<"$(py file-facts "$out_dir/$name")"
printf '%s %s %s\n' "$out_dir/$name" "$size" "$digest"
