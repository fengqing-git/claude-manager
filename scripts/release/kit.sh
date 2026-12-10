#!/usr/bin/env bash
# The release kit: everything a second Mac needs to sign, notarize and release Claude Manager
# with release.sh (docs/release.md 〈兩人發版〉), in one encrypted disk image.
#
#   kit.sh export <kit.dmg> [--identity <SHA-1>]   on the Mac that has them
#          [--notary-key <AuthKey_<id>.p8> --key-id <id> --issuer <uuid>]
#   kit.sh import <kit.dmg> [--platform <p>]       on the other Mac
#   kit.sh notary <AuthKey_<id>.p8> --key-id <id> --issuer <uuid>
#   kit.sh check [--platform macos|windows|all]
#
# The passphrase is typed in the terminal (or, when standard input is not one, its first line);
# it is never an argument or an environment variable, never printed and never written to a file.
set -euo pipefail
set +o xtrace
umask 077

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
prog=kit.sh
team="6ZFGXDJSXR"
release_home="${CM_KIT_RELEASE_HOME:-$HOME/.local/share/claude-manager-release}"
keychain="${CM_KIT_KEYCHAIN:-$HOME/Library/Keychains/login.keychain-db}"
notary_profile="${CM_NOTARY_PROFILE:-claude-manager-notary}"
release_sh="${CM_KIT_RELEASE_SH:-$root/release.sh}"
if [[ -n ${CM_KIT_NOTARYTOOL:-} ]]; then
    notarytool=("$CM_KIT_NOTARYTOOL")
else
    notarytool=(xcrun notarytool)
fi
volume_name="Claude Manager release kit"
min_passphrase=12

say() { printf '%s\n' "$*" >&2; }
die() {
    say "$prog: $*"
    exit 1
}

usage() {
    sed -n '5,9p' "${BASH_SOURCE[0]}" | sed 's/^#  //' >&2
    exit 2
}

work="" mounted=""
cleanup() {
    if [[ -n $mounted ]]; then
        hdiutil detach -quiet "$mounted" 2>/dev/null || hdiutil detach -quiet -force "$mounted" 2>/dev/null || true
        rmdir "$mounted" 2>/dev/null || true
    fi
    [[ -z $work ]] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

new_work() {
    work="$(mktemp -d "${TMPDIR:-/tmp}/cm-kit.XXXXXX")"
    chmod 700 "$work"
}

# ---- the passphrase ----

passphrase=""
read_passphrase() {
    local again=""
    if [[ -t 0 ]]; then
        IFS= read -rs -p "Kit passphrase: " passphrase || true
        printf '\n' >&2
        if [[ ${1:-} == confirm ]]; then
            IFS= read -rs -p "Kit passphrase again: " again || true
            printf '\n' >&2
            [[ $passphrase == "$again" ]] || die "the two passphrases differ"
        fi
    else
        IFS= read -r passphrase || [[ -n $passphrase ]] || die "no passphrase on standard input"
    fi
    ((${#passphrase} >= min_passphrase)) ||
        die "the passphrase must be at least $min_passphrase characters"
}

# ---- the keychain identity ----

# "<SHA-1> <name>" of each Developer ID Application identity of the team in the keychain that has
# not expired or been revoked (an untrusted one is listed: its chain may be missing here).
developer_ids() {
    security find-identity -p codesigning "$keychain" 2>/dev/null |
        awk '/Valid identities only/ { exit } { print }' |
        sed -n -E 's/^ *[0-9]+\) ([0-9A-F]{40}) "(Developer ID Application: .* \('"$team"'\))"( \(CSSMERR_TP_NOT_TRUSTED\))?$/\1 \2/p' |
        awk '{ $1 = tolower($1); print }' | sort -u
}

valid_identity() {
    security find-identity -v -p codesigning "$keychain" 2>/dev/null |
        awk '{ print tolower($2) }' | grep -qx "$1"
}

# The Swift helper that moves one identity in and out of the keychain as PKCS #12.
helper=""
build_helper() {
    command -v xcrun >/dev/null 2>&1 || die "xcrun is missing (xcode-select --install)"
    helper="$work/kit_identity"
    CLANG_MODULE_CACHE_PATH="$work/module-cache" xcrun swiftc -O -suppress-warnings \
        -module-cache-path "$work/module-cache" -o "$helper" "$root/scripts/release/kit_identity.swift" ||
        die "could not build scripts/release/kit_identity.swift (needs the Xcode command line tools)"
}

# ---- the kit's inventory ----

# kit.json: what the kit holds and each file's SHA-256 (scripts/release/kit_inventory.py).
write_inventory() {
    python3 -I "$root/scripts/release/kit_inventory.py" write "$1" "$team" "$2" "$3" "$4"
}

# Checks the mounted kit against its kit.json; prints "<SHA-1> <keyId or -> <issuerId or ->".
check_inventory() {
    python3 -I "$root/scripts/release/kit_inventory.py" check "$1" "$team"
}

attach() {
    mounted="$(mktemp -d "${TMPDIR:-/tmp}/cm-kit-volume.XXXXXX")"
    if ! printf '%s\0' "$passphrase" | hdiutil attach -quiet -stdinpass -nobrowse -readonly -noautoopen \
        -mountpoint "$mounted" "$1" 2>/dev/null; then
        rmdir "$mounted" 2>/dev/null || true
        mounted=""
        die "could not open $1: wrong passphrase, or not a release kit"
    fi
}

detach() {
    hdiutil detach -quiet "$mounted" || hdiutil detach -quiet -force "$mounted"
    rmdir "$mounted" 2>/dev/null || true
    mounted=""
}

# ---- export ----

do_export() {
    local out="" chosen="" line count name sha1 not_after kit dmg notary_key="" key_id="" issuer=""
    while (($#)); do
        case $1 in
            --identity) [[ $# -ge 2 ]] || usage && chosen="$(tr 'A-F' 'a-f' <<<"$2")" && shift ;;
            --notary-key) [[ $# -ge 2 ]] || usage && notary_key=$2 && shift ;;
            --key-id) [[ $# -ge 2 ]] || usage && key_id=$2 && shift ;;
            --issuer) [[ $# -ge 2 ]] || usage && issuer=$2 && shift ;;
            -*) usage ;;
            *) [[ -z $out ]] || usage && out=$1 ;;
        esac
        shift
    done
    [[ -n $out ]] || usage
    [[ $out == *.dmg ]] || die "the kit's file name must end in .dmg"
    [[ ! -e $out && ! -L $out ]] || die "$out already exists; choose another name"
    [[ -d $(dirname "$out") ]] || die "no folder for $out"
    [[ -d $release_home && ! -L $release_home ]] || die "no release folder at $release_home"
    [[ -f $release_home/updates/release-private.pem ]] ||
        die "the release key is not at $release_home/updates/release-private.pem"
    line="$(find "$release_home" -type l -print -quit)"
    [[ -z $line ]] || die "the release folder holds a link: $line"
    line="$(find "$release_home" ! -type f ! -type d -print -quit)"
    [[ -z $line ]] || die "the release folder holds something other than files: $line"

    count=0 sha1="" name=""
    while read -r line; do
        [[ -n $line ]] || continue
        if [[ -z $chosen || ${line%% *} == "$chosen" ]]; then
            count=$((count + 1))
            sha1=${line%% *} name=${line#* }
        fi
    done < <(developer_ids)
    if ((count == 0)); then
        die "no Developer ID Application identity of team $team${chosen:+ with SHA-1 $chosen} in $keychain"
    elif ((count > 1)); then
        say "More than one Developer ID Application identity of team $team:"
        developer_ids | sed 's/^/  /' >&2
        die "name the one to export with --identity <SHA-1>"
    fi
    [[ -f $release_home/windows/release-private.pem ]] ||
        say "note: no Windows runtime key in $release_home/windows; the other Mac cannot release for Windows"
    # The notarization key may stay where it was downloaded: --notary-key puts it in the kit only.
    if [[ -n $notary_key || -n $key_id || -n $issuer ]]; then
        [[ -n $notary_key && -n $key_id && -n $issuer ]] || usage
        check_notary_key "$notary_key" "$key_id" "$issuer"
        [[ ! -e $release_home/notary ]] ||
            die "$release_home/notary already holds a notarization key; leave out --notary-key"
    elif [[ ! -f $release_home/notary/notary.json ]]; then
        say "note: no notarization key (--notary-key, or kit.sh notary); the other Mac cannot notarize"
    fi

    read_passphrase confirm
    new_work
    build_helper
    kit="$work/kit"
    mkdir -m 700 "$kit"
    say "Exporting $name from the keychain (macOS may ask you to allow it)"
    printf '%s\n' "$passphrase" | "$helper" export "$keychain" "$sha1" "$kit/identity.p12" "$kit/identity.cer" ||
        die "could not export the identity"
    not_after="$(/usr/bin/openssl x509 -inform DER -in "$kit/identity.cer" -noout -enddate | sed 's/^notAfter=//')"
    cp -R "$release_home" "$kit/release"
    if [[ -n $notary_key ]]; then
        install -d -m 700 "$kit/release/notary"
        install -m 600 "$notary_key" "$kit/release/notary/AuthKey_$key_id.p8"
        write_notary_ids "$kit/release/notary" "$key_id" "$issuer"
    fi
    find "$kit/release" -name .DS_Store -delete
    find "$kit/release" -type d -exec chmod 700 {} +
    find "$kit/release" -type f -exec chmod 600 {} +
    write_inventory "$kit" "$sha1" "$name" "$not_after"

    dmg="$work/kit.dmg"
    printf '%s\0' "$passphrase" | hdiutil create -quiet -encryption AES-256 -stdinpass -fs APFS \
        -volname "$volume_name" -format UDZO -srcfolder "$kit" "$dmg" ||
        die "could not create the encrypted image"
    rm -rf "$kit"
    # The image must open with the passphrase and hold exactly what was put in.
    attach "$dmg"
    check_inventory "$mounted" >/dev/null
    detach
    # Not mv: across volumes it tries to keep the temporary folder's group.
    cp -n "$dmg" "$out"
    chmod 600 "$out"
    say ""
    say "Wrote $out ($(wc -c <"$out" | tr -d ' ') bytes, sha256 $(shasum -a 256 "$out" | cut -d' ' -f1))"
    say "  identity: $name (SHA-1 $sha1, valid until $not_after)"
    say "  release files: $(cd "$release_home" && find . -type f ! -name .DS_Store | sed 's|^\./||' | sort | tr '\n' ' ')"
    say "Give the file and the passphrase to the other person through two different channels."
}

# ---- import ----

# Stops before anything changes when a release file here differs from the kit's.
check_conflicts() {
    local source=$1 file relative target
    while IFS= read -r -d '' file; do
        relative=${file#"$source"/}
        target="$release_home/$relative"
        if [[ -e $target || -L $target ]] && ! { [[ -f $target && ! -L $target ]] && cmp -s "$file" "$target"; }; then
            die "$target already exists with other contents; move it away first (nothing was changed)"
        fi
    done < <(find "$source" -type f -print0)
}

install_release_files() {
    local source=$1 file relative target
    install -d -m 700 "$release_home"
    while IFS= read -r -d '' file; do
        relative=${file#"$source"/}
        target="$release_home/$relative"
        install -d -m 700 "$(dirname "$target")"
        if [[ ! -e $target ]]; then
            install -m 600 "$file" "$target"
        fi
        chmod 600 "$target"
    done < <(find "$source" -type f -print0)
}

store_notary() {
    local key_id=$1 issuer=$2 key="$release_home/notary/AuthKey_$1.p8"
    [[ -f $key ]] || die "the notarization key is not at $key"
    say "Storing the notarization credentials as keychain profile $notary_profile (asks Apple to check them)"
    "${notarytool[@]}" store-credentials "$notary_profile" --key "$key" --key-id "$key_id" --issuer "$issuer" ||
        die "notarytool could not store the notarization credentials; run: scripts/release/kit.sh notary $key --key-id $key_id --issuer $issuer"
}

run_release_check() {
    say ""
    say "What release.sh still needs on this Mac (release.sh --check --platform $1):"
    "$release_sh" --check --platform "$1"
}

do_import() {
    local dmg="" platform=macos facts sha1 key_id issuer
    while (($#)); do
        case $1 in
            --platform) [[ $# -ge 2 ]] || usage && platform=$2 && shift ;;
            -*) usage ;;
            *) [[ -z $dmg ]] || usage && dmg=$1 ;;
        esac
        shift
    done
    [[ -n $dmg ]] || usage
    case $platform in macos | windows | all) ;; *) die "--platform must be macos, windows or all" ;; esac
    [[ -f $dmg ]] || die "no kit at $dmg"
    read_passphrase
    new_work
    attach "$dmg"
    facts="$(check_inventory "$mounted")"
    read -r sha1 key_id issuer <<<"$facts"
    check_conflicts "$mounted/release"

    if developer_ids | grep -q "^$sha1 "; then
        say "The identity $sha1 is already in $keychain"
    else
        build_helper
        say "Importing the signing identity into $keychain"
        printf '%s\n' "$passphrase" | "$helper" import "$keychain" "$mounted/identity.p12" >/dev/null ||
            die "could not import the identity into $keychain"
        say "  the first time codesign uses it, macOS asks; choose 永遠允許 (Always Allow)"
    fi
    install_release_files "$mounted/release"
    say "Installed the release files in $release_home (files 600, folders 700)"
    detach
    if ! valid_identity "$sha1"; then
        say "note: macOS does not trust the identity yet: the Developer ID intermediate certificate is"
        say "  missing. Xcode installs it; or add \"Developer ID - G2\" from https://www.apple.com/certificateauthority/"
    fi
    if [[ $key_id != - ]]; then
        store_notary "$key_id" "$issuer"
    else
        say "note: the kit has no notarization key; this Mac cannot notarize until kit.sh notary is run"
    fi
    if ! run_release_check "$platform"; then
        say "The kit is imported; install what is listed above before releasing from this Mac."
    else
        say "The kit is imported; this Mac can release."
    fi
}

# ---- notary ----

# An App Store Connect API key <.p8> with its <key ID> and <issuer ID>, as App Store Connect gives them.
check_notary_key() {
    [[ $2 =~ ^[A-Z0-9]{10}$ ]] || die "the key ID is the 10 characters App Store Connect shows"
    [[ $3 =~ ^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$ ]] ||
        die "the issuer ID is the UUID App Store Connect shows above the keys"
    [[ -f $1 && ! -L $1 ]] || die "no key file at $1"
    /usr/bin/openssl pkey -in "$1" -noout 2>/dev/null ||
        die "$1 is not an App Store Connect API key (.p8)"
}

# notary.json in <folder>: the key's two identifiers, nothing secret.
write_notary_ids() {
    python3 -I -c 'import json, sys
with open(sys.argv[1], "w", encoding="utf-8") as stream:
    json.dump({"keyId": sys.argv[2], "issuerId": sys.argv[3]}, stream)
    stream.write("\n")' "$1/notary.json" "$2" "$3"
    chmod 600 "$1/notary.json"
}

do_notary() {
    local source="" key_id="" issuer="" target
    while (($#)); do
        case $1 in
            --key-id) [[ $# -ge 2 ]] || usage && key_id=$2 && shift ;;
            --issuer) [[ $# -ge 2 ]] || usage && issuer=$2 && shift ;;
            -*) usage ;;
            *) [[ -z $source ]] || usage && source=$1 ;;
        esac
        shift
    done
    [[ -n $source && -n $key_id && -n $issuer ]] || usage
    check_notary_key "$source" "$key_id" "$issuer"
    target="$release_home/notary/AuthKey_$key_id.p8"
    install -d -m 700 "$release_home" "$release_home/notary"
    if [[ -e $target ]]; then
        cmp -s "$source" "$target" || die "$target already exists with another key; move it away first"
    else
        install -m 600 "$source" "$target"
    fi
    write_notary_ids "$release_home/notary" "$key_id" "$issuer"
    store_notary "$key_id" "$issuer"
    say "Stored. Delete the downloaded copy of the key yourself once this works (release.sh --check)."
}

# ---- check ----

do_check() {
    local platform=macos missing=0 line sha1
    while (($#)); do
        case $1 in
            --platform) [[ $# -ge 2 ]] || usage && platform=$2 && shift ;;
            *) usage ;;
        esac
        shift
    done
    case $platform in macos | windows | all) ;; *) die "--platform must be macos, windows or all" ;; esac
    line="$(developer_ids | head -n 1)"
    if [[ -z $line ]]; then
        say "missing: a Developer ID Application identity of team $team in $keychain"
        missing=1
    else
        sha1=${line%% *}
        if valid_identity "$sha1"; then
            say "ok: ${line#* } ($sha1)"
        else
            say "missing: the Developer ID intermediate certificate (${line#* } is not trusted)"
            missing=1
        fi
    fi
    if "${notarytool[@]}" history --keychain-profile "$notary_profile" >/dev/null 2>&1; then
        say "ok: notarization profile $notary_profile"
    else
        say "missing: notarization profile $notary_profile (kit.sh notary, or import a kit)"
        missing=1
    fi
    for line in updates/release-private.pem windows/release-private.pem; do
        if [[ $line == windows/* && $platform == macos ]]; then continue; fi
        if [[ -f $release_home/$line ]]; then
            say "ok: $release_home/$line"
        else
            say "missing: $release_home/$line"
            missing=1
        fi
    done
    # Releasing needs only the profile; the key file matters for handing it over (export).
    [[ -f $release_home/notary/notary.json ]] ||
        say "note: no notarization key in $release_home/notary; kit.sh export needs --notary-key to hand it over"
    run_release_check "$platform" || missing=1
    return "$missing"
}

[[ $# -ge 1 ]] || usage
[[ $(uname -s) == Darwin ]] || die "the release kit is for macOS"
command=$1
shift
case $command in
    export) do_export "$@" ;;
    import) do_import "$@" ;;
    notary) do_notary "$@" ;;
    check) do_check "$@" ;;
    -h | --help) usage ;;
    *) usage ;;
esac
