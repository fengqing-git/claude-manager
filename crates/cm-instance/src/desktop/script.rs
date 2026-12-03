//! The root scripts that install and update Claude Desktop, and what their output means.
//!
//! Each starts with a `# cm-desktop:` line naming it. `root` is empty in production and a
//! scratch folder in the tests, which run the scripts with stand-ins for apt and friends.

use super::{
    DISPLAY_PATH, Hashes, LAUNCHER, LAUNCHER_PATH, PACKAGES, PORTAL, PORTAL_PATH, PORTALS_CONF,
    PORTALS_CONF_PATH, STATE_PATH,
};
use crate::packages::scripts::{AptLine, DOWNLOAD_SIZE, parse_line, settle};

/// Anthropic's key for its Linux packages; the downloaded key must be exactly this one.
pub(super) const KEY_URL: &str = "https://downloads.claude.ai/claude-desktop/key.asc";
pub(super) const KEY_FINGERPRINT: &str = "31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE";
const KEYRING_PATH: &str = "/usr/share/keyrings/claude-desktop-archive-keyring.asc";
const LIST_PATH: &str = "/etc/apt/sources.list.d/claude-desktop.list";
/// Relative to apt's own folder, for an update of this list alone.
const LIST_NAME: &str = "sources.list.d/claude-desktop.list";
const REPOSITORY: &str = "deb [arch=amd64,arm64 signed-by=/usr/share/keyrings/claude-desktop-archive-keyring.asc] https://downloads.claude.ai/claude-desktop/apt/stable stable main";
/// Outside what curl (1–99), apt (100) and the shell (126 and up) exit with.
pub(super) const EXIT_DAMAGED: u32 = 121;
pub(super) const EXIT_UNSUPPORTED: u32 = 122;
pub(super) const EXIT_SIGNING_KEY: u32 = 123;
/// The marker before a phase's name.
pub(super) const PHASE: &str = "cm-desktop-phase ";
pub(super) const DELIMITER: &str = "CM_DESKTOP_END";

/// Where a script is. Only the network phase is watched for stalls: before it the script
/// may wait for apt's own runs, after it dpkg unpacks for minutes without the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Preparing,
    Network,
    /// dpkg is installing what apt downloaded.
    Unpacking,
    Files,
}

/// What a line of the scripts' output says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Line {
    Phase(Phase),
    /// apt will download this many bytes for the install.
    Size(u64),
    /// Anything else, for the log.
    Other,
}

pub(super) fn parse(line: &str) -> Line {
    match line.strip_prefix(PHASE) {
        Some("network") => return Line::Phase(Phase::Network),
        Some("files") => return Line::Phase(Phase::Files),
        _ => {}
    }
    // APT::Status-Fd: dpkg's progress follows the downloads.
    if line.starts_with("pmstatus:") {
        return Line::Phase(Phase::Unpacking);
    }
    match parse_line(line) {
        AptLine::Size(size) => Line::Size(size),
        AptLine::Percent(_) | AptLine::Other => Line::Other,
    }
}

/// Installs whatever of Claude Desktop is missing, then our files from stdin (the display
/// program, checked against `hashes`), the launcher and the portal's files, then the stamp.
pub(super) fn install(root: &str, hashes: &Hashes) -> String {
    let packages = PACKAGES.join(" ");
    let repository = cm_guest::quote(REPOSITORY);
    format!(
        r#"# cm-desktop: install
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}work=$(mktemp -d "${{TMPDIR:-/run}}/cm-desktop.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
# Stdin is the display program: take all of it before anything else could read from it.
cat > "$work/display"
exec </dev/null
printf '%s  %s\n' {display} "$work/display" | sha256sum --strict --quiet -c - || {{
    echo "the display program arrived damaged" >&2
    exit {EXIT_DAMAGED}
}}
arch=$(dpkg --print-architecture)
case "$arch" in
    amd64|arm64) ;;
    *)
        echo "Claude Desktop has no Linux build for $arch" >&2
        exit {EXIT_UNSUPPORTED}
        ;;
esac
missing=
for name in {packages}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || missing="$missing $name"
done
if [ -n "$missing" ]; then
    echo "installing:$missing"
{settle}    echo "{PHASE}network"
    if ! command -v curl >/dev/null || ! command -v gpg >/dev/null || [ ! -s /etc/ssl/certs/ca-certificates.crt ]; then
        update
        apt-get -o DPkg::Lock::Timeout=600 install -y --no-install-recommends curl gnupg ca-certificates
    fi
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --max-filesize 65536 \
        --connect-timeout 30 --max-time 300 --retry 3 -o "$work/key.asc" {KEY_URL}
    mkdir -m 0700 "$work/gnupg"
    found=$(gpg --batch --quiet --homedir "$work/gnupg" --with-colons --show-keys "$work/key.asc" 2>/dev/null |
        awk -F: '$1 == "pub" {{ primary = 1; next }} primary && $1 == "fpr" {{ print $10 }} {{ primary = 0 }}')
    if [ "$found" != {KEY_FINGERPRINT} ]; then
        echo "the key at {KEY_URL} is not the pinned {KEY_FINGERPRINT}" >&2
        exit {EXIT_SIGNING_KEY}
    fi
    install -d -m 0755 "$root/usr/share/keyrings" "$root/etc/apt/sources.list.d"
    install -m 0644 "$work/key.asc" "$root{KEYRING_PATH}.tmp"
    mv -f "$root{KEYRING_PATH}.tmp" "$root{KEYRING_PATH}"
    printf '%s\n' {repository} > "$root{LIST_PATH}.tmp"
    chmod 0644 "$root{LIST_PATH}.tmp"
    mv -f "$root{LIST_PATH}.tmp" "$root{LIST_PATH}"
    update
    size=$(apt-get -qq --print-uris install -y --no-install-recommends {packages} | awk '{{ size += $3 }} END {{ printf "%d", size }}')
    echo "{DOWNLOAD_SIZE}$size"
    apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install -y --no-install-recommends {packages}
fi
echo "{PHASE}files"
install -d -m 0755 "$root/usr/local/libexec/cm"
install -m 0755 "$work/display" "$root{DISPLAY_PATH}.tmp"
mv -f "$root{DISPLAY_PATH}.tmp" "$root{DISPLAY_PATH}"
cat > "$root{LAUNCHER_PATH}.tmp" <<'{DELIMITER}'
{LAUNCHER}{DELIMITER}
chmod 0755 "$root{LAUNCHER_PATH}.tmp"
printf '%s  %s\n' {launcher} "$root{LAUNCHER_PATH}.tmp" | sha256sum --strict --quiet -c -
mv -f "$root{LAUNCHER_PATH}.tmp" "$root{LAUNCHER_PATH}"
install -d -m 0755 "$root{portal_folder}"
cat > "$root{PORTAL_PATH}.tmp" <<'{DELIMITER}'
{PORTAL}{DELIMITER}
chmod 0644 "$root{PORTAL_PATH}.tmp"
mv -f "$root{PORTAL_PATH}.tmp" "$root{PORTAL_PATH}"
cat > "$root{PORTALS_CONF_PATH}.tmp" <<'{DELIMITER}'
{PORTALS_CONF}{DELIMITER}
chmod 0644 "$root{PORTALS_CONF_PATH}.tmp"
mv -f "$root{PORTALS_CONF_PATH}.tmp" "$root{PORTALS_CONF_PATH}"
stamp
"#,
        prelude = prelude(root, hashes),
        display = hashes.display,
        launcher = hashes.launcher,
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
        portal_folder = folder_of(PORTAL_PATH),
    )
}

/// Asks Claude Desktop's repository alone for a newer Claude Desktop and installs it, then
/// records the check. Our files are current when this runs.
pub(super) fn update(root: &str, hashes: &Hashes) -> String {
    format!(
        r#"# cm-desktop: update
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
{prelude}{settle}echo "{PHASE}network"
update -o Dir::Etc::sourcelist={LIST_NAME} -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0
size=$(apt-get -qq --print-uris install --only-upgrade -y --no-install-recommends claude-desktop | awk '{{ size += $3 }} END {{ printf "%d", size }}')
echo "{DOWNLOAD_SIZE}$size"
apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install --only-upgrade -y --no-install-recommends claude-desktop
echo "{PHASE}files"
stamp
"#,
        prelude = prelude(root, hashes),
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
    )
}

/// What both scripts share: where things go, apt's index update (which does not wait for
/// another apt holding the lists, so it tries a few times), and the stamp.
fn prelude(root: &str, hashes: &Hashes) -> String {
    format!(
        r#"root={root}
update() {{
    tries=1
    until apt-get -o DPkg::Lock::Timeout=600 "$@" update; do
        [ "$tries" -lt 3 ] || return 1
        tries=$((tries + 1))
        sleep 10
    done
}}
stamp() {{
    install -d -m 0755 "$root{state_folder}"
    printf 'display=%s\nlauncher=%s\nportal=%s\nchecked=%s\n' {display} {launcher} {portal} "$(date +%s)" > "$root{STATE_PATH}.tmp"
    mv -f "$root{STATE_PATH}.tmp" "$root{STATE_PATH}"
}}
"#,
        root = cm_guest::quote(root),
        state_folder = folder_of(STATE_PATH),
        display = hashes.display,
        launcher = hashes.launcher,
        portal = hashes.portal,
    )
}

pub(super) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("/", |(folder, _)| folder)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "script_tests.rs"]
mod tests;
