//! The root scripts that install and update Google Chrome, and the status script.
//!
//! Each starts with a `# cm-browser:` line naming it. Their progress markers and exit codes are
//! Claude Desktop's (`desktop::script`), whose installer runs them. `root` is empty in
//! production and a scratch folder in the tests, which run them with stand-ins for apt and
//! friends.

use super::super::script::{
    DELIMITER, DROP_PLACING, EXIT_DAMAGED, EXIT_SIGNING_KEY, EXIT_UNSUPPORTED, PENDING, PHASE,
    PLACE, folder_of,
};
use super::super::{
    CHROME_LAUNCHER_PATH, DISPLAY_PATH, Hashes, PORTAL, PORTAL_PATH, PORTALS_CONF,
    PORTALS_CONF_PATH,
};
use super::{LAUNCHER, LOCK_PATH, PACKAGES, STATE_PATH};
use crate::packages::scripts::{DOWNLOAD_SIZE, settle};

const KEY_URL: &str = "https://dl.google.com/linux/linux_signing_key.pub";
/// Google's key for its Linux repositories. The file at [`KEY_URL`] holds an obsolete one as
/// well, so only this key is exported from it and trusted.
const KEY_FINGERPRINT: &str = "EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796";
pub(super) const KEYRING_PATH: &str = "/usr/share/keyrings/cm-google-chrome.gpg";
/// A name of our own: the package manages `google-chrome.list` itself.
pub(super) const LIST_PATH: &str = "/etc/apt/sources.list.d/cm-google-chrome.list";
/// Relative to apt's own folder, for an update of this list alone.
const LIST_NAME: &str = "sources.list.d/cm-google-chrome.list";
const REPOSITORY: &str = "https://dl.google.com/linux/chrome/deb/ stable main";
/// What the package reads to decide whether to add a repository of its own.
const DEFAULTS_PATH: &str = "/etc/default/google-chrome";
/// Where apt puts what it downloads, and leaves it.
const ARCHIVES: &str = "/var/cache/apt/archives";
/// How long an update waits for a Chrome that is starting, in seconds: longer than that start
/// holds [`LOCK_PATH`] (`cm-chrome-session`).
const START_WAIT_S: u32 = 90;
const SETTLE_UNITS: &str = "apt-daily.service apt-daily-upgrade.service";
const MAX_STAMP_BYTES: usize = 1024;

/// Installs whatever of Chrome and its packages is missing. With `files`, also our files: the
/// display program from stdin (checked against `files`), Chrome's launcher and the portal's
/// files, and the lock its sessions take. Then the stamp.
pub(super) fn install(root: &str, files: Option<&Hashes>) -> String {
    let packages = PACKAGES.join(" ");
    let (receive, place) = match files {
        Some(hashes) => (receive_display(hashes), place_files(hashes)),
        None => ("exec </dev/null\n".to_owned(), String::new()),
    };
    format!(
        r#"# cm-browser: install
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}{receive}arch=$(dpkg --print-architecture)
case "$arch" in
    amd64|arm64) ;;
    *)
        echo "Google Chrome has no Linux build for $arch" >&2
        exit {EXIT_UNSUPPORTED}
        ;;
esac
drop_package_sources
missing=
for name in {packages}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || missing="$missing $name"
done
if [ -n "$missing" ] || [ ! -s "$root{KEYRING_PATH}" ] || [ ! -s "$root{LIST_PATH}" ]; then
    echo "installing:$missing"
{settle}    echo "{PHASE}network"
    if ! command -v curl >/dev/null || ! command -v gpg >/dev/null || [ ! -s /etc/ssl/certs/ca-certificates.crt ]; then
        update
        apt-get -o DPkg::Lock::Timeout=600 install -y --no-install-recommends curl gnupg ca-certificates
    fi
    trust_google
    # One that an interrupted run's package left would clash with ours.
    drop_package_sources
    update
    size=$(apt-get -qq --print-uris install -y --no-install-recommends {packages} | awk '{{ size += $3 }} END {{ printf "%d", size }}')
    echo "{DOWNLOAD_SIZE}$size"
    apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install -y --no-install-recommends {packages}
    drop_package_sources
fi
echo "{PHASE}files"
{place}stamp
"#,
        prelude = prelude(root, files),
        settle = settle(SETTLE_UNITS),
    )
}

/// Asks Google's repository alone for a newer Chrome, with the signing key taken afresh
/// (Google rotates its subkeys), downloads and installs it, also while Chrome is open, as on
/// any Linux computer: the running one keeps its files, which dpkg replaces rather than writes
/// over, and offers to relaunch in its own menu. Then records the check.
///
/// Only a start may not meet half of the new files: it holds a shared lock on [`LOCK_PATH`]
/// (`cm-chrome-session`), so this waits for one that is under way, and one that comes while
/// this installs waits for it. A session from a launcher before that holds the lock for as long
/// as it is open, and its display program would not know a replaced Chrome as the one to close:
/// then this says [`PENDING`], records nothing, and the download stays for the next time.
pub(super) fn update(root: &str) -> String {
    format!(
        r#"# cm-browser: update
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}arch=$(dpkg --print-architecture)
make_lock
exec 9<"$root{LOCK_PATH}"
{settle}echo "{PHASE}network"
trust_google
drop_package_sources
update -o Dir::Etc::sourcelist={LIST_NAME} -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0
size=$(apt-get -qq --print-uris install --only-upgrade -y --no-install-recommends google-chrome-stable | awk '{{ size += $3 }} END {{ printf "%d", size }}')
echo "{DOWNLOAD_SIZE}$size"
apt-get -o DPkg::Lock::Timeout=600 install --only-upgrade --download-only -y --no-install-recommends google-chrome-stable 9<&-
if ! flock -x -w {START_WAIT_S} 9; then
    echo "{PENDING}"
    echo "Google Chrome was opened by an earlier launcher; what was downloaded installs once it is closed"
    exit 0
fi
apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install --only-upgrade -y --no-install-recommends google-chrome-stable 9<&-
# apt keeps every one it downloaded, 140 MB each.
rm -f -- "$root{ARCHIVES}"/google-chrome-stable_*.deb
drop_package_sources
echo "{PHASE}files"
stamp
"#,
        prelude = prelude(root, None),
        settle = settle(SETTLE_UNITS),
    )
}

/// What both scripts share: the work folder; placing files (`place`); apt's index update (tried
/// a few times, as it does not wait for another apt holding the lists); the pinned key and our
/// source; removing what the package adds of its own, which would clash with ours and trust the
/// key for every repository; and the stamp, which keeps the hashes of our files unless this run
/// places them.
fn prelude(root: &str, files: Option<&Hashes>) -> String {
    let hashes = match files {
        Some(hashes) => format!(
            "printf 'display=%s\\nlauncher=%s\\nportal=%s\\n' {} {} {}",
            hashes.display, hashes.launcher, hashes.portal
        ),
        None => format!(
            "if [ -f \"$root{STATE_PATH}\" ]; then grep -v '^checked=' \"$root{STATE_PATH}\" || true; fi"
        ),
    };
    format!(
        r##"root={root}
work=$(mktemp -d "${{TMPDIR:-/run}}/cm-chrome.XXXXXX")
trap '{DROP_PLACING}; drop_package_sources; rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
{PLACE}update() {{
    tries=1
    until apt-get -o DPkg::Lock::Timeout=600 "$@" update; do
        [ "$tries" -lt 3 ] || return 1
        tries=$((tries + 1))
        sleep 10
    done
}}
drop_package_sources() {{
    # The package's own files go. In anyone else's, only the entries for Chrome are commented
    # out, with the file as it was kept beside it (apt ignores *.save).
    for name in google-chrome google-chrome-stable; do
        rm -f -- "$root/etc/apt/sources.list.d/$name.list" "$root/etc/apt/sources.list.d/$name.sources"
    done
    for list in "$root"/etc/apt/sources.list.d/*.list; do
        [ "$list" != "$root{LIST_PATH}" ] &&
            grep -qs '^[[:space:]]*deb[^#]*dl\.google\.com/linux/chrome' "$list" || continue
        comment_out "$list" '/^[ \t]*deb[^#]*dl\.google\.com\/linux\/chrome/ {{ $0 = "# " $0 }} {{ print }}'
    done
    for list in "$root"/etc/apt/sources.list.d/*.sources; do
        grep -v '^#' "$list" 2>/dev/null | grep -q 'dl\.google\.com/linux/chrome' || continue
        comment_out "$list" 'BEGIN {{ RS = ""; FS = "\n" }}
            {{
                found = 0
                for (i = 1; i <= NF; i++) if ($i !~ /^#/ && $i ~ /dl\.google\.com\/linux\/chrome/) found = 1
                if (NR > 1) print ""
                for (i = 1; i <= NF; i++) print (found && $i !~ /^#/ ? "# " $i : $i)
            }}'
    done
    rm -f -- "$root/etc/apt/trusted.gpg.d/google-chrome.gpg" "$root/etc/apt/trusted.gpg.d/google-chrome.asc"
}}
comment_out() {{
    awk "$2" "$1" > "$work/source" || return 0
    cp -p -- "$1" "$1.save"
    cat "$work/source" > "$1"
}}
pinned_gpg() {{
    gpg --batch --quiet --no-autostart --homedir "$work/gnupg" --no-default-keyring --keyring "$work/gnupg/all.gpg" "$@"
}}
trust_google() {{
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-filesize 1048576 \
        --connect-timeout 30 --max-time 300 --retry 3 -o "$work/google.pub" {KEY_URL}
    mkdir -m 0700 "$work/gnupg"
    pinned_gpg --import "$work/google.pub" >/dev/null 2>&1 || true
    pinned_gpg --export {KEY_FINGERPRINT} > "$work/pinned.gpg" 2>/dev/null || true
    found=$(pinned_gpg --with-colons --show-keys "$work/pinned.gpg" 2>/dev/null |
        awk -F: '$1 == "pub" {{ primary = 1; next }} primary && $1 == "fpr" {{ print $10; primary = 0 }}')
    if [ "$found" != {KEY_FINGERPRINT} ]; then
        echo "the key at {KEY_URL} does not hold the pinned {KEY_FINGERPRINT}" >&2
        exit {EXIT_SIGNING_KEY}
    fi
    install -d -m 0755 "$root{keyring_folder}" "$root{list_folder}" "$root{defaults_folder}"
    printf '%s\n' 'repo_add_once="false"' 'repo_reenable_on_distupgrade="false"' > "$root{DEFAULTS_PATH}.tmp"
    chmod 0644 "$root{DEFAULTS_PATH}.tmp"
    mv -f "$root{DEFAULTS_PATH}.tmp" "$root{DEFAULTS_PATH}"
    install -m 0644 "$work/pinned.gpg" "$root{KEYRING_PATH}.tmp"
    mv -f "$root{KEYRING_PATH}.tmp" "$root{KEYRING_PATH}"
    printf 'deb [arch=%s signed-by={KEYRING_PATH}] {REPOSITORY}\n' "$arch" > "$root{LIST_PATH}.tmp"
    chmod 0644 "$root{LIST_PATH}.tmp"
    mv -f "$root{LIST_PATH}.tmp" "$root{LIST_PATH}"
}}
stamp() {{
    install -d -m 0755 "$root{state_folder}"
    {{
        {hashes}
        printf 'checked=%s\n' "$(date +%s)"
    }} > "$root{STATE_PATH}.tmp"
    mv -f "$root{STATE_PATH}.tmp" "$root{STATE_PATH}"
}}
make_lock() {{
    install -d -m 0755 "$root{state_folder}"
    [ -f "$root{LOCK_PATH}" ] || : > "$root{LOCK_PATH}"
}}
"##,
        root = cm_guest::quote(root),
        keyring_folder = folder_of(KEYRING_PATH),
        list_folder = folder_of(LIST_PATH),
        defaults_folder = folder_of(DEFAULTS_PATH),
        state_folder = folder_of(STATE_PATH),
    )
}

/// Takes the display program from stdin, before anything else could read from it.
fn receive_display(hashes: &Hashes) -> String {
    format!(
        r#"cat > "$work/display"
exec </dev/null
printf '%s  %s\n' {display} "$work/display" | sha256sum --strict --quiet -c - || {{
    echo "the display program arrived damaged" >&2
    exit {EXIT_DAMAGED}
}}
"#,
        display = hashes.display,
    )
}

fn place_files(hashes: &Hashes) -> String {
    format!(
        r#"make_lock
install -d -m 0755 "$root{programs}" "$root{portal_folder}"
place "$work/display" "$root{DISPLAY_PATH}" 0755
cat > "$work/launcher" <<'{DELIMITER}'
{LAUNCHER}{DELIMITER}
printf '%s  %s\n' {launcher} "$work/launcher" | sha256sum --strict --quiet -c -
place "$work/launcher" "$root{CHROME_LAUNCHER_PATH}" 0755
cat > "$work/portal" <<'{DELIMITER}'
{PORTAL}{DELIMITER}
place "$work/portal" "$root{PORTAL_PATH}" 0644
cat > "$work/portals.conf" <<'{DELIMITER}'
{PORTALS_CONF}{DELIMITER}
place "$work/portals.conf" "$root{PORTALS_CONF_PATH}" 0644
"#,
        programs = folder_of(DISPLAY_PATH),
        portal_folder = folder_of(PORTAL_PATH),
        launcher = hashes.launcher,
    )
}

/// Prints `arch`, a `missing` line for each package or file not in place, the stamp's lines
/// after `stamp `, and the time, as Claude Desktop's does.
pub(super) fn status() -> String {
    format!(
        r#"# cm-browser: status
printf 'arch %s\n' "$(dpkg --print-architecture 2>/dev/null)"
for name in {packages}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || echo "missing $name"
done
for file in {KEYRING_PATH} {LIST_PATH}; do
    [ -s "$file" ] || echo "missing $file"
done
for file in {DISPLAY_PATH} {CHROME_LAUNCHER_PATH}; do
    [ -f "$file" ] && [ -x "$file" ] && [ ! -L "$file" ] || echo "missing $file"
done
for file in {PORTAL_PATH} {PORTALS_CONF_PATH}; do
    [ -f "$file" ] && [ ! -L "$file" ] || echo "missing $file"
done
if [ -f {STATE_PATH} ] && [ ! -L {STATE_PATH} ]; then
    head -c {MAX_STAMP_BYTES} {STATE_PATH} | sed 's/^/stamp /'
fi
printf 'now %s\n' "$(date +%s)"
"#,
        packages = PACKAGES.join(" "),
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "script_tests.rs"]
mod tests;
