//! The root scripts of the `Packages` step, and what their output means.
//!
//! Each script starts with a `# cm-packages:` line naming it, which is also how the test guest
//! tells them apart.

use std::fmt::Write as _;

use super::lock::Pin;

/// Lists every requested package that is not installed; empty output means all are.
pub(crate) fn missing_script(requested: &[String]) -> String {
    format!(
        "# cm-packages: missing\nfor name in {}; do\n    [ \"$(dpkg-query -W -f='${{db:Status-Status}}' \"$name\" 2>/dev/null)\" = installed ] || echo \"$name\"\ndone\n",
        words(requested)
    )
}

/// Leaves apt with binary package indexes only: `deb-src` in a deb822 `Types:` field is
/// dropped (a stanza with nothing else is disabled with `Enabled: no`), and one-line
/// `deb-src` entries are commented out. Files change only when their text does, by atomic
/// replacement that keeps their mode and owner, so running it again changes nothing.
pub(crate) const SOURCES_SCRIPT: &str = r#"# cm-packages: sources
set -eu
root=/etc/apt
deb822='
function flush(   i) {
    if (count == 0) return
    if (types && only_source) {
        if (enabled) lines[enabled] = "Enabled: no"
        else lines[types] = lines[types] "\nEnabled: no"
    }
    for (i = 1; i <= count; i++) print lines[i]
    count = 0; types = 0; enabled = 0; only_source = 0
}
/^[ \t]*$/ { flush(); print; next }
{
    lines[++count] = $0
    field = tolower($0)
    if (field ~ /^types[ \t]*:/) {
        value = substr($0, index($0, ":") + 1)
        kept = ""; binary = 0; source = 0
        total = split(value, words, /[ \t]+/)
        for (i = 1; i <= total; i++) {
            if (words[i] == "") continue
            if (words[i] == "deb-src") { source = 1; continue }
            kept = kept (kept == "" ? "" : " ") words[i]
            binary = 1
        }
        if (source && binary) lines[count] = "Types: " kept
        else if (source) { types = count; only_source = 1 }
    } else if (field ~ /^enabled[ \t]*:/) {
        enabled = count
    }
}
END { flush() }
'
for file in "$root/sources.list" "$root"/sources.list.d/*.list "$root"/sources.list.d/*.sources; do
    [ -f "$file" ] && [ ! -L "$file" ] || continue
    temporary=$(mktemp "$root/.cm-sources.XXXXXX")
    cp -p -- "$file" "$temporary"
    case "$file" in
        *.sources) awk "$deb822" "$file" > "$temporary" ;;
        *) sed 's/^[[:space:]]*deb-src[[:space:]]/# &/' "$file" > "$temporary" ;;
    esac
    if cmp -s "$file" "$temporary"; then
        rm -f -- "$temporary"
    else
        mv -f -- "$temporary" "$file"
        echo "apt sources: no more source package indexes in $file"
    fi
done
"#;

/// Exit code of a script that gave up waiting for the dpkg lock: another apt or dpkg, such as
/// one an ended attempt left behind, still holds it. Outside what dpkg (1, 2), curl (1–99),
/// apt (100) and the shell (126 and up) exit with.
pub(crate) const EXIT_LOCKED: u32 = 124;

/// Whether dpkg's locks under the folder in `$1` are free, waiting up to `$2` seconds; dpkg
/// takes them with `fcntl`, which no shell tool asks about.
const DPKG_UNLOCKED: &str = r#"import fcntl, os, sys, time
folder, deadline = sys.argv[1], time.monotonic() + float(sys.argv[2])
def held():
    for name in ("lock-frontend", "lock"):
        try:
            descriptor = os.open(os.path.join(folder, name), os.O_RDWR | os.O_NOFOLLOW)
        except OSError:
            continue
        try:
            fcntl.lockf(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            return True
        finally:
            os.close(descriptor)
    return False
while held():
    if time.monotonic() >= deadline:
        sys.exit(1)
    time.sleep(1)
"#;

/// Waits for the image's automatic apt runs, often busy right at first boot, and for the
/// dpkg lock, then finishes anything an interrupted run left half configured; `dpkg` itself
/// does not wait for its lock. A lock still held exits with [`EXIT_LOCKED`]. Scripts that set
/// `root` (tests) find dpkg's folder under it. Not to be indented: it holds Python.
pub(crate) fn settle(units: &str) -> String {
    format!(
        r#"dpkg_unlocked() {{
    command -v python3 >/dev/null 2>&1 || return 0
    python3 -IS -c {program} "${{root:-}}/var/lib/dpkg" "$1"
}}
waited=0
while systemctl is-active --quiet {units} && [ "$waited" -lt 600 ]; do
    sleep 5
    waited=$((waited + 5))
done
dpkg_unlocked 600 || {{
    echo "another apt or dpkg still holds the dpkg lock" >&2
    exit {EXIT_LOCKED}
}}
dpkg --configure -a || {{
    status=$?
    dpkg_unlocked 0 || {{
        echo "another apt or dpkg holds the dpkg lock" >&2
        exit {EXIT_LOCKED}
    }}
    exit "$status"
}}
"#,
        program = cm_guest::quote(DPKG_UNLOCKED),
    )
}

/// Installs the pinned packages from the archive on stdin without downloading anything.
///
/// Packages already installed at the pinned version or newer are left alone. The others are
/// copied into a private apt archives folder under the names apt itself would give them
/// (APT 3.0 refuses `--no-download` with only the files' own paths), and apt may neither
/// remove, downgrade nor change held packages. The packages setup asked for stay manually
/// installed; the rest are marked automatic, as apt would have. Nothing is left behind.
pub(crate) fn offline_script(pins: &[Pin], requested: &[String]) -> String {
    let mut checksums = String::new();
    let mut list = String::new();
    for pin in pins {
        let digest: String = pin
            .sha256
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let _ = writeln!(checksums, "{digest}  {}", pin.file);
        let _ = writeln!(
            list,
            "{} {} {} {}",
            pin.file,
            pin.package,
            pin.version,
            pin.archive_name()
        );
    }
    let dependencies: Vec<String> = pins
        .iter()
        .map(|pin| pin.package.clone())
        .filter(|package| !requested.contains(package))
        .collect();
    format!(
        r#"# cm-packages: offline
set -eu
export DEBIAN_FRONTEND=noninteractive
umask 022
work=$(mktemp -d /run/cm-packages.XXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$work/files" "$work/archives"
# Stdin is the archive: take it all before anything else could read from it.
tar -x -f - -C "$work/files" --no-same-owner --no-same-permissions
exec </dev/null
cd "$work/files"
sha256sum --strict --quiet -c - <<'CM_PACKAGES_END'
{checksums}CM_PACKAGES_END
[ "$(ls -A | wc -l)" -eq {count} ]
{settle}set --
installing=
while read -r file name version archive; do
    current=$(dpkg-query -W -f='${{db:Status-Status}} ${{Version}}' "$name" 2>/dev/null || true)
    case "$current" in
        'installed '*)
            if dpkg --compare-versions "${{current#installed }}" ge "$version"; then
                continue
            fi
            ;;
    esac
    cp -- "$file" "$work/archives/$archive"
    set -- "$@" "$work/files/$file"
    installing="$installing $name"
done <<'CM_PACKAGES_END'
{list}CM_PACKAGES_END
if [ "$#" -gt 0 ]; then
    echo "installing from the packages that ship with Claude Manager:$installing"
    apt-get \
        -o DPkg::Lock::Timeout=600 \
        -o Acquire::Retries=0 \
        -o "Dir::Cache::archives=$work/archives" \
        -o Dir::Cache::pkgcache= \
        -o Dir::Cache::srcpkgcache= \
        -o APT::Get::allow-downgrades=false \
        -o APT::Get::allow-change-held-packages=false \
        --no-download --no-remove --no-install-recommends install -y "$@"
    for name in {dependencies}; do
        case " $installing " in
            *" $name "*) apt-mark auto "$name" >/dev/null || echo "cannot mark $name as automatically installed" >&2 ;;
        esac
    done
fi
for name in {requested}; do
    [ "$(dpkg-query -W -f='${{db:Status-Status}}' "$name" 2>/dev/null)" = installed ] || {{
        echo "$name is not installed" >&2
        exit 1
    }}
done
"#,
        settle = settle("apt-daily-upgrade.service"),
        count = pins.len(),
        dependencies = words(&dependencies),
        requested = words(requested),
    )
}

/// The marker before the size of what `apt-get install` will download.
pub(crate) const DOWNLOAD_SIZE: &str = "cm-download-size ";

/// Today's way, when the shipped packages cannot be used: from Debian, through the proxy.
/// `APT::Status-Fd` adds `dlstatus:` lines to stdout, and the size of the install's download
/// comes first, so the step can show how far it is.
pub(crate) fn network_script(requested: &[String]) -> String {
    let requested = words(requested);
    format!(
        r#"# cm-packages: network
set -eu
export DEBIAN_FRONTEND=noninteractive
{settle}apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 update
size=$(apt-get -qq --print-uris install -y --no-install-recommends {requested} | awk '{{ size += $3 }} END {{ printf "%d", size }}')
echo "{DOWNLOAD_SIZE}$size"
apt-get -o DPkg::Lock::Timeout=600 -o APT::Status-Fd=1 install -y --no-install-recommends {requested}
"#,
        settle = settle("apt-daily.service apt-daily-upgrade.service"),
    )
}

/// Package names were checked against Debian's rules (no shell characters).
fn words(names: &[String]) -> String {
    names.join(" ")
}

/// What a line of the network script says about the download.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AptLine {
    /// The install will download this many bytes.
    Size(u64),
    /// apt's progress over everything it downloads now, in percent.
    Percent(f64),
    /// Anything else: a line for the log.
    Other,
}

pub(crate) fn parse_line(line: &str) -> AptLine {
    if let Some(size) = line.strip_prefix(DOWNLOAD_SIZE) {
        return size.trim().parse().map_or(AptLine::Other, AptLine::Size);
    }
    // dlstatus:<item>:<percent>:<message>
    let mut fields = line.splitn(4, ':');
    if fields.next() == Some("dlstatus") {
        let percent = fields
            .nth(1)
            .and_then(|percent| percent.parse::<f64>().ok());
        if let Some(percent) = percent.filter(|percent| (0.0..=100.0).contains(percent)) {
            return AptLine::Percent(percent);
        }
    }
    AptLine::Other
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "scripts_tests.rs"]
mod tests;
