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
# 1: wait for Apple, staple, and require the ticket. 0 (release.sh --without-notarization): ship
# the Developer ID app before Apple answers and send it to be notarized on the side
# (docs/release.md 〈在公證完成前發布〉).
notarize_wait=1
# Set by check_gatekeeper: 1 when Gatekeeper takes the app for notarized software.
mac_notarized=0
# The last version signed by the earlier self-signed certificate: its apps cannot install a
# Developer ID release themselves, so the first one's notes ask their users to reinstall once.
mac_self_signed_last=0.1.58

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

# Gatekeeper's verdict on <app>, the release's app. Normally check_notarized. With
# --without-notarization Apple may not have answered yet: Gatekeeper must still take the app for
# the team's Developer ID software, notarized (accepted) or not yet (Unnotarized Developer ID);
# any other verdict stops. Sets mac_notarized.
check_gatekeeper() {
    local app=$1 assessment
    mac_notarized=0
    if ((notarize_wait)); then
        check_notarized "$app"
        mac_notarized=1
        return 0
    fi
    assessment="$(spctl --assess -vvv --type exec "$app" 2>&1)" || true
    if [[ $assessment != *"origin=Developer ID Application: "*"($mac_team)"* ]]; then
        say "$assessment"
        stop "Gatekeeper does not take $app for Developer ID software of team $mac_team"
    elif [[ $assessment == *": accepted"* && $assessment == *"source=Notarized Developer ID"* ]]; then
        mac_notarized=1
    elif [[ $assessment == *": rejected"* && $assessment == *"source=Unnotarized Developer ID"* ]]; then
        say "note: $(basename "$app") is Developer ID software Apple has not notarized yet"
    else
        say "$assessment"
        stop "Gatekeeper does not take $app for Developer ID software, notarized or not yet"
    fi
}

# --without-notarization, after the checks: sends <zip> (the release's own zip) to Apple's notary
# service without waiting, once per build, and keeps what to follow it by in <record>. Nothing is
# sent for an app Gatekeeper already takes as notarized, a record already kept (sending the same
# build again does not help), or in a dry run; without credentials it warns and sends nothing.
follow_notarization() {
    local zip=$1 record=$2 work id
    ((!notarize_wait)) || return 0
    if ((mac_notarized)); then
        say "  Apple has notarized this build"
        return 0
    fi
    if [[ -f $record ]]; then
        read -r id _ <<<"$(python3 -I "$root/scripts/release/notary.py" recorded "$record")"
        say "  sent to Apple before as submission $id: xcrun notarytool info $id --keychain-profile $notary_profile"
        return 0
    fi
    if ((dry_run)); then
        say "dry run: would send $(basename "$zip") to Apple's notary service without waiting"
        return 0
    fi
    check_notary
    if [[ -n $notary_problem ]]; then
        say "warning: $(basename "$zip") is signed but not sent to Apple: $notary_problem"
        return 0
    fi
    work="$(mktemp -d "$tmp/notarize.XXXXXX")"
    say "Sending $(basename "$zip") to Apple's notary service (not waiting for the answer)"
    if ! xcrun notarytool submit "$zip" --keychain-profile "$notary_profile" --output-format json \
        >"$work/submit.json" 2>"$work/submit.err"; then
        head -n 20 "$work/submit.err" >&2
        say "warning: $(basename "$zip") was not sent to Apple; send it later (docs/release.md 〈在公證完成前發布〉)"
        return 0
    fi
    id="$(python3 -I "$root/scripts/release/notary.py" record "$work/submit.json" "$zip" "$record")" ||
        die "Apple's notary service gave no submission for $zip"
    say "  submission $id; follow it with: xcrun notarytool info $id --keychain-profile $notary_profile"
}

# The notes for the macOS pointer and the release text when the latest published macOS version is
# <previous> (empty when there is none): <notes or -> with scripts/release/notes-macos-reinstall.json
# appended, written to <out>, when <previous> came from the self-signed certificate (its users must
# reinstall once); otherwise <notes> as they are. Prints the notes file to use.
mac_release_notes() {
    local notes=$1 previous=$2 out=$3
    if [[ -z $previous ]] || py older "$mac_self_signed_last" "$previous" 2>/dev/null; then
        printf '%s\n' "$notes"
        return 0
    fi
    python3 -I "$root/scripts/release/release_notes.py" with-notice "$notes" \
        "$root/scripts/release/notes-macos-reinstall.json" "$version" "$out.raw"
    py notes "$out.raw" "$out" >/dev/null
    printf '%s\n' "$out"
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
