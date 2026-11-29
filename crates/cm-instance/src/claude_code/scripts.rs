//! The guest scripts: the installer for the latest or for one release, root's pin record, and
//! reading the installed version.

use cm_model::ClaudeVersion;

/// The pinned installer's exit status when the release does not exist: the download server
/// answered 404 for its manifest. Nothing the official installer or `claude install` uses.
pub(crate) const UNRELEASED_EXIT: u32 = 79;

/// The longest first word of `claude --version` taken as a version.
const MAX_VERSION_WORD: usize = 48;

/// Runs as the user while Linux follows the latest release: a pinned release's download cut
/// short (kept for the next attempt to continue) is not needed any more. Nothing installs at
/// this point of a boot.
pub(super) const CLEAR_DOWNLOADS_SCRIPT: &str = "# cm-claude-code: downloads
rm -f -- \"$HOME\"/.claude/downloads/claude-[0-9]*-linux-*
";

/// Runs as the user. A missing, broken or hung `claude` prints nothing.
pub(super) const VERSION_SCRIPT: &str =
    "timeout 30 \"$HOME/.local/bin/claude\" --version 2>/dev/null | head -n 1\n";

/// Runs as the user through the session launcher (which puts `~/.local/bin` first in PATH).
///
/// Following the latest release: a working `claude` stays as it is (it updates itself),
/// otherwise the official installer puts the latest one in place.
///
/// Held to one release ([`PINNED_INSTALL_SCRIPT`]): nothing happens when `claude --version`
/// already says it. A release the download server does not know ends with [`UNRELEASED_EXIT`]
/// before anything is changed. Otherwise the build of that release is downloaded and checked as
/// the official installer does it, and installed by its own `claude install <version>`.
///
/// Not `curl … | bash -s <version>`, nor `claude install <version>` from another build: both
/// download the release through Claude Code, which gives up after its own deadline (10 minutes;
/// on a slow proxy a switch never finished), and the official installer fetches the latest build
/// first, a second download of the same size.
pub(crate) fn install_script(pinned: Option<ClaudeVersion>) -> String {
    let Some(version) = pinned else {
        return LATEST_INSTALL_SCRIPT.to_owned();
    };
    // Plain digits and dots (`ClaudeVersion`), so it needs no quoting; quoted all the same.
    format!(
        "want={}\n{PINNED_INSTALL_SCRIPT}",
        cm_guest::quote(&version.to_string())
    )
}

/// Runs after a line setting `want`.
pub(super) const PINNED_INSTALL_SCRIPT: &str = include_str!("install-pinned.sh");

const LATEST_INSTALL_SCRIPT: &str = r#"if "$HOME/.local/bin/claude" --version >/dev/null 2>&1; then
    echo "Claude Code is already installed"
    exit 0
fi
exec bash -o pipefail -c 'curl --proto =https --proto-redir =https -fsSL https://claude.ai/install.sh | bash'
"#;

/// Where PAM puts the environment of every SSH session (`pam_env`, which the image's
/// `/etc/pam.d/sshd` runs with `UsePAM yes`): plain `ssh … command`, other shells than sh and
/// bash, editors' remote sessions, which neither the session launcher nor `/etc/profile.d` reach.
pub(crate) const PAM_ENVIRONMENT: &str = "/etc/environment";

/// The line Claude Manager keeps in [`PAM_ENVIRONMENT`] while the account is held to a release,
/// right after [`PAM_ENVIRONMENT_NOTE`]; nothing else in that file is touched.
pub(crate) const PAM_ENVIRONMENT_LINE: &str = "DISABLE_AUTOUPDATER=1";
pub(crate) const PAM_ENVIRONMENT_NOTE: &str =
    "# Claude Manager: this account is held to one Claude Code release";

/// Root script: [`cm_guest::assets::CLAUDE_PIN`] holds the release, or is gone without one; the
/// same goes for Claude Manager's line in [`PAM_ENVIRONMENT`]. Writes only what differs, each
/// file through a temporary one; other lines of the environment file stay as they are.
pub(super) fn pin_script(pinned: Option<ClaudeVersion>) -> String {
    let want = pinned
        .map(|version| version.to_string())
        .unwrap_or_default();
    format!(
        r#"# cm-claude-code: pin
set -eu
file={file}
want={want}
envfile={envfile}
note={note}
line={line}
has_line() {{
    [ -f "$envfile" ] && awk -v note="$note" -v line="$line" \
        'previous == note && $0 == line {{ found = 1 }} {{ previous = $0 }} END {{ exit !found }}' \
        "$envfile"
}}
replace_env() {{
    cat > "$envfile.cm-tmp"
    chmod 0644 "$envfile.cm-tmp"
    mv -f -- "$envfile.cm-tmp" "$envfile"
}}
if [ -z "$want" ]; then
    rm -f -- "$file"
    if has_line; then
        awk -v note="$note" -v line="$line" '
            held {{ held = 0; if ($0 == line) next; print note }}
            $0 == note {{ held = 1; next }}
            {{ print }}
            END {{ if (held) print note }}' "$envfile" | replace_env
    fi
    exit 0
fi
if ! has_line; then
    {{
        if [ -f "$envfile" ]; then
            awk '{{ print }}' "$envfile"
        fi
        printf '%s\n%s\n' "$note" "$line"
    }} | replace_env
fi
if [ -f "$file" ] && [ ! -L "$file" ] && [ "$(cat -- "$file")" = "$want" ]; then
    exit 0
fi
install -d -m 0755 "${{file%/*}}"
printf '%s\n' "$want" > "$file.tmp"
chmod 0644 "$file.tmp"
mv -f -- "$file.tmp" "$file"
"#,
        file = cm_guest::quote(cm_guest::assets::CLAUDE_PIN),
        want = cm_guest::quote(&want),
        envfile = cm_guest::quote(PAM_ENVIRONMENT),
        note = cm_guest::quote(PAM_ENVIRONMENT_NOTE),
        line = cm_guest::quote(PAM_ENVIRONMENT_LINE),
    )
}

/// The first word of `claude --version`'s first line, when it is short and looks like a version.
pub(super) fn version_word(output: &str) -> Option<String> {
    let word = output.lines().next()?.split_whitespace().next()?;
    let is_plausible = word.len() <= MAX_VERSION_WORD
        && word.starts_with(|first: char| first.is_ascii_digit())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte));
    is_plausible.then(|| word.to_owned())
}
