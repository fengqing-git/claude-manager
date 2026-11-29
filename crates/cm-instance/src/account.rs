//! Which Claude account Linux is signed in with, as Claude Code records it in
//! `~/.claude.json` (`oauthAccount`): the address, and the plan the CLI writes beside it; and,
//! in the same round trip, the installed CLI's version as `claude --version` prints it, and
//! whether the stored sign-in has ended.
//!
//! The file also holds per-project settings and can be large, so only these few values are
//! extracted inside Linux (Python ships with the cloud image, since cloud-init needs it).
//! The address is shown to the user and never logged; the plan and the version are only
//! reported for team-managed seats (`docs/monitoring.md`), never shown or logged.
//!
//! When Anthropic refuses to renew a sign-in, Claude Code blanks the tokens in
//! `~/.claude/.credentials.json` (`claudeAiOauth`) or marks it `loginEnded`, while
//! `~/.claude.json` still names the account. Only that yes or no leaves Linux: never a token,
//! nor how long one is.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use serde_json::Value;

use crate::error::Result;
use crate::runtime::Inner;

/// Runs as the user and prints one JSON object with whichever of the fields are short
/// strings, plus `claudeVersion`, the first line `claude --version` printed (given at most a
/// few seconds), and `loginEnded: true` when the stored sign-in has ended, when someone is
/// signed in. Both files are read from `$CLAUDE_CONFIG_DIR` when that is an absolute path, as
/// Claude Code does. Any problem (no file, not JSON, no account) prints `{}` or nothing; an
/// unreadable credentials file says nothing of the sign-in. Values are bounded so the answer
/// always fits in [`MAX_OUTPUT`].
const SCRIPT: &str = r#"case "${CLAUDE_CONFIG_DIR:-}" in
/*) file="$CLAUDE_CONFIG_DIR/.claude.json"; credentials="$CLAUDE_CONFIG_DIR/.credentials.json" ;;
*) file="$HOME/.claude.json"; credentials="$HOME/.claude/.credentials.json" ;;
esac
[ -f "$file" ] || exit 0
version=$(timeout 3 "$HOME/.local/bin/claude" --version 2>/dev/null | head -n 1)
exec python3 -I -c '
import json, sys
LIMITS = {"emailAddress": 254, "planDisplayName": 64, "seatTier": 64, "billingType": 64,
          "organizationType": 64, "organizationRateLimitTier": 64, "userRateLimitTier": 64}
def has_ended(path):
    try:
        with open(path, encoding="utf-8") as source:
            text = source.read(65537)
        login = json.loads(text).get("claudeAiOauth") if len(text) <= 65536 else None
    except Exception:
        return False
    if not isinstance(login, dict):
        return False
    ended = login.get("loginEnded")
    if ended is True or (isinstance(ended, str) and ended != ""):
        return True
    access = login.get("accessToken")
    return login.get("refreshToken") == "" and not (isinstance(access, str) and access != "")
try:
    with open(sys.argv[1], encoding="utf-8") as source:
        account = json.load(source).get("oauthAccount") or {}
    values = {key: account.get(key) for key in LIMITS}
    found = {key: value for key, value in values.items() if isinstance(value, str) and len(value) <= LIMITS[key]}
    if "emailAddress" in found and 0 < len(sys.argv[2]) <= 64:
        found["claudeVersion"] = sys.argv[2]
    if "emailAddress" in found and has_ended(sys.argv[3]):
        found["loginEnded"] = True
except Exception:
    found = {}
sys.stdout.buffer.write(json.dumps(found, ensure_ascii=False).encode("utf-8", "replace") + b"\n")
' "$file" "$version" "$credentials"
"#;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 4 * 1024;
/// RFC 5321 limits a path to 256 octets, the address itself to 254.
const MAX_EMAIL_LEN: usize = 254;
/// What the account server keeps of each plan value, in characters.
const MAX_PLAN_NAME: usize = 64;
const MAX_SEAT_TIER: usize = 32;
const MAX_BILLING_TYPE: usize = 32;
const MAX_RATE_TIER: usize = 32;
/// The longest version the account server keeps.
const MAX_VERSION: usize = 48;

/// Who Claude Code in Linux is signed in as, the plan it recorded for that account, and
/// which Claude Code is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedInAccount {
    pub email: String,
    pub plan: ClaudePlan,
    /// The version `claude --version` printed, its first word only (`2.1.327`), when it
    /// answered in time with something short and printable; not otherwise checked.
    pub claude_version: Option<String>,
    /// Claude Code still names the account, but its stored sign-in has ended (Anthropic
    /// would not renew it): nothing works there until someone signs in again.
    pub has_login_ended: bool,
}

/// The account's Claude plan as Claude Code records it; a value is `None` when the CLI did
/// not write it or it was not a short string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaudePlan {
    /// `planDisplayName`, such as `Team`, `Max` or `Pro`.
    pub name: Option<String>,
    /// `seatTier`, such as `team_standard` or `team_premium`.
    pub seat_tier: Option<String>,
    /// `billingType`.
    pub billing_type: Option<String>,
    /// The usage tier, `userRateLimitTier` or else `organizationRateLimitTier`, such as
    /// `default_claude_max_5x`.
    pub rate_tier: Option<String>,
}

impl ClaudePlan {
    /// The CLI recorded none of it (a version from before these fields, say).
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.seat_tier.is_none()
            && self.billing_type.is_none()
            && self.rate_tier.is_none()
    }
}

pub(crate) async fn signed_in(inner: &Arc<Inner>) -> Result<Option<SignedInAccount>> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let output = client.run(SCRIPT, options).await?;
    if !output.status.is_success() || output.truncated {
        tracing::debug!(instance = %inner.spec.id, status = ?output.status, "cannot read the signed-in account");
        return Ok(None);
    }
    Ok(parse(&output.stdout_text()))
}

/// The script's answer: `None` unless it names a plausible address.
pub(crate) fn parse(output: &str) -> Option<SignedInAccount> {
    let fields: serde_json::Map<String, Value> = serde_json::from_str(output.trim()).ok()?;
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    Some(SignedInAccount {
        email: email(text("emailAddress")?)?,
        plan: ClaudePlan {
            name: plan_text(text("planDisplayName"), MAX_PLAN_NAME).or_else(|| {
                plan_name(
                    text("organizationType"),
                    [text("organizationRateLimitTier"), text("userRateLimitTier")],
                )
            }),
            seat_tier: plan_text(text("seatTier"), MAX_SEAT_TIER),
            billing_type: plan_text(text("billingType"), MAX_BILLING_TYPE),
            rate_tier: plan_text(text("userRateLimitTier"), MAX_RATE_TIER)
                .or_else(|| plan_text(text("organizationRateLimitTier"), MAX_RATE_TIER)),
        },
        claude_version: text("claudeVersion").and_then(version_word),
        has_login_ended: fields.get("loginEnded") == Some(&Value::Bool(true)),
    })
}

/// The plan's name from the kind of organization Claude Code records (`claude_pro`, …) when it
/// records no display name, as current versions don't; Max says which tier its rate limit is.
fn plan_name(organization: Option<&str>, rate_tiers: [Option<&str>; 2]) -> Option<String> {
    let organization = plan_text(organization, MAX_PLAN_NAME)?;
    let name = match organization.as_str() {
        "claude_pro" => "Pro".to_owned(),
        "claude_max" => {
            let tier = rate_tiers.into_iter().flatten().find_map(|tier| {
                ["20x", "5x"]
                    .into_iter()
                    .find(|size| tier.ends_with(&format!("_{size}")))
            });
            tier.map_or_else(|| "Max".to_owned(), |size| format!("Max {size}"))
        }
        "claude_team" => "Team".to_owned(),
        "claude_enterprise" => "Enterprise".to_owned(),
        "claude_free" => "Free".to_owned(),
        _ => organization,
    };
    Some(name)
}

/// The first word of `claude --version`'s line (`2.1.327 (Claude Code)`), if it is short and
/// plain.
fn version_word(line: &str) -> Option<String> {
    let word = line.split_whitespace().next()?;
    (word.len() <= MAX_VERSION && word.bytes().all(|byte| byte.is_ascii_graphic()))
        .then(|| word.to_owned())
}

/// The address, if it looks like one.
fn email(text: &str) -> Option<String> {
    let text = text.trim();
    let (local, domain) = text.split_once('@')?;
    let is_plausible = text.len() <= MAX_EMAIL_LEN
        && !local.is_empty()
        && domain.contains('.')
        && !domain.contains('@')
        && !text
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    is_plausible.then(|| text.to_owned())
}

/// A plan value as the account server keeps it: without control characters and the
/// invisible ones that can disguise text, trimmed. `None` when nothing is left or it is
/// longer than the server takes, which would cost the whole entry there.
fn plan_text(value: Option<&str>, most: usize) -> Option<String> {
    let kept: String = value?
        .chars()
        .filter(|&character| !character.is_control() && !is_disguising(character))
        .collect();
    let kept = kept.trim();
    (!kept.is_empty() && kept.chars().count() <= most).then(|| kept.to_owned())
}

fn is_disguising(character: char) -> bool {
    matches!(
        character,
        '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

#[cfg(test)]
mod tests;
