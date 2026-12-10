# shellcheck shell=bash
# shellcheck disable=SC2034,SC2154 # the sourcing scripts set and read these variables
# The macOS release's signature and notarization (docs/release.md 〈Developer ID 與公證〉), sourced
# after lib.sh by release.sh and scripts/release/make-patch.sh. Callers set root, prog and dry_run;
# notarizing also needs target_dir.

# The Apple team whose Developer ID Application certificate signs every macOS release.
mac_team="6ZFGXDJSXR"
# notarytool's keychain profile: xcrun notarytool store-credentials <profile> (scripts/release/kit.sh notary).
notary_profile="${CM_NOTARY_PROFILE:-claude-manager-notary}"
# How long to wait for Apple's answer; a new team's first submissions can take hours.
notary_timeout="${CM_NOTARY_TIMEOUT:-2h}"
notary_problem=""

# What a release's app or helper with <identifier> must meet: Apple's Developer ID chain and the
# team, not one certificate, so a renewed certificate still meets it, as it meets the app's own
# designated requirement.
mac_requirement() {
    printf '=identifier "%s" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "%s"' \
        "$1" "$mac_team"
}

# Any certificate Apple issued to the team, such as the Apple Development one of a local test.
mac_team_requirement() {
    printf '=identifier "%s" and anchor apple generic and certificate leaf[subject.OU] = "%s"' "$1" "$mac_team"
}

# The keychain's valid Developer ID Application identities of the team: `<SHA-1> "<name>"` a line.
developer_ids() {
    security find-identity -v -p codesigning 2>/dev/null |
        sed -n -E "s/^ *[0-9]+\) ([0-9A-F]{40}) (\"Developer ID Application: .* \($mac_team\)\")$/\1 \2/p" | sort -u
}

# Whether <identity> (a SHA-1 or a name, as CM_SIGN_IDENTITY takes it) is one of those.
is_developer_id() {
    local sha name
    while read -r sha name; do
        [[ -n $sha ]] || continue
        [[ $(tr 'a-f' 'A-F' <<<"$1") == "$sha" || "\"$1\"" == "$name" ]] && return 0
    done <<<"$(developer_ids)"
    return 1
}

# The signature of the app or helper <bundle> with <identifier> must be the team's Developer ID. A
# dry run takes another certificate of the team (a local test build) once it says a real run stops.
check_mac_signer() {
    local bundle=$1 identifier=$2
    codesign --verify --deep --strict -R "$(mac_requirement "$identifier")" "$bundle" 2>/dev/null && return 0
    if codesign --verify --deep --strict -R "$(mac_team_requirement "$identifier")" "$bundle" 2>/dev/null; then
        stop "$bundle is signed by team $mac_team, but not with its Developer ID Application certificate"
        return 0
    fi
    die "$bundle is not $identifier signed with the Developer ID of team $mac_team"
}

# Whether the app <old> would install <new> itself: <new> meets <old>'s designated requirement, as
# apps/desktop/src-tauri/src/update/macos.rs checks it; an app signed ad hoc requires nothing. An
# app signed by the earlier self-signed certificate refuses every Developer ID release.
accepts_update() {
    local requirement
    requirement="$(codesign --display --requirements - "$1" 2>/dev/null | sed -n 's/^designated => //p')"
    [[ -n $requirement ]] || return 0
    codesign --verify --deep --strict -R "=$requirement" "$2" >/dev/null 2>&1
}

# Whether notarytool has working credentials; sets notary_problem when not. It asks Apple.
check_notary() {
    notary_problem=""
    if ! command -v xcrun >/dev/null 2>&1 ||
        ! xcrun notarytool history --keychain-profile "$notary_profile" --output-format json >/dev/null 2>&1; then
        notary_problem="notarytool has no working credentials under the keychain profile \"$notary_profile\" (scripts/release/kit.sh notary, or CM_NOTARY_PROFILE; docs/release.md)"
    fi
}

# Sends the signed <app> to Apple's notary service, staples the ticket to it and checks that
# Gatekeeper accepts it. Without credentials (check_notary) a real run stops before this.
notarize_app() {
    local app=$1 work id status
    if [[ -n $notary_problem ]]; then
        stop "the app is not notarized: $notary_problem"
        return 0
    fi
    # The upload is the size of the app: next to the build, not in $TMPDIR on the system disk.
    mkdir -p "$target_dir"
    work="$(mktemp -d "$target_dir/notarize.XXXXXX")"
    ditto -c -k --sequesterRsrc --keepParent "$app" "$work/upload.zip"
    say "Notarizing $(basename "$app") with Apple (usually a few minutes)"
    xcrun notarytool submit "$work/upload.zip" --keychain-profile "$notary_profile" --wait \
        --timeout "$notary_timeout" --output-format json >"$work/submit.json" 2>"$work/submit.err" || true
    read -r id status <<<"$(python3 -I "$root/scripts/release/notary.py" result "$work/submit.json")"
    if [[ $status == unknown && $id != - ]] &&
        xcrun notarytool info "$id" --keychain-profile "$notary_profile" --output-format json \
            >"$work/info.json" 2>/dev/null; then
        read -r _ status <<<"$(python3 -I "$root/scripts/release/notary.py" result "$work/info.json")"
    fi
    if [[ $status == "In Progress" || $status == unknown ]] && [[ $id != - ]]; then
        rm -f "$work/upload.zip"
        die "Apple has not finished checking submission $id after $notary_timeout (a new team's first submissions can take hours). When xcrun notarytool info $id --keychain-profile $notary_profile says Accepted, run release.sh again with --rebuild; CM_NOTARY_TIMEOUT waits longer"
    fi
    if [[ $status != Accepted ]]; then
        if [[ $id != - ]] &&
            xcrun notarytool log "$id" --keychain-profile "$notary_profile" "$work/log.json" >/dev/null 2>&1; then
            python3 -I "$root/scripts/release/notary.py" issues "$work/log.json" >&2 || true
        else
            head -n 20 "$work/submit.err" >&2
        fi
        die "Apple did not notarize the app ($status, submission $id); the problems are above"
    fi
    rm -rf "$work"
    xcrun stapler staple -q "$app" || die "could not staple the notarization ticket to $app"
    check_notarized "$app"
}

# <app> carries its notarization ticket, and Gatekeeper accepts it as notarized Developer ID
# software, as it does for a download.
check_notarized() {
    local app=$1 assessment
    if ! xcrun stapler validate -q "$app" >/dev/null 2>&1; then
        stop "$app carries no notarization ticket (build it again with --rebuild once notarytool has credentials)"
        return 0
    fi
    assessment="$(spctl --assess -vvv --type exec "$app" 2>&1)" || true
    if [[ $assessment != *": accepted"* || $assessment != *"source=Notarized Developer ID"* ]]; then
        say "$assessment"
        stop "Gatekeeper does not accept $app as notarized Developer ID software"
    fi
}
