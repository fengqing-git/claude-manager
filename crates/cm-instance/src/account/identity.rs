//! Who an account's use of Claude counts as. An account's Linux can hold two sign-ins: Claude
//! Code's own, and Claude Desktop's, which the Code tab records (`desktop/account_hook.py`) and
//! Claude Code, with nobody signed in there, copies into `~/.claude.json`. This is the one place
//! that decides between them (`docs/monitoring.md`〈桌面版〉).

use serde::Deserialize;

/// What Claude Code in Linux signs in with; only asked while Claude Desktop recorded an account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CliLogin {
    /// Nothing: an account it names is only a copy of Claude Desktop's.
    #[default]
    None,
    /// A long-lived token, an API key or the like, or it could not be told.
    Configured,
    /// A sign-in of its own, perhaps one that ended.
    Stored,
}

/// What Claude Code works with where that is not an account it is signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignInKind {
    /// An API, paid for by use: Anthropic's own, a gateway's or a cloud's.
    Api,
    /// The long-lived token of a subscription.
    Token,
    /// Something, though not what.
    Unsure,
}

/// What the person answered when Claude Code asked whether to work with the `ANTHROPIC_API_KEY`
/// that is set for it. One they agreed to is an API like any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyAnswer {
    /// Nothing yet: it asks as its next conversation starts.
    Unasked,
    /// No: it works with whatever else there is.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) email: String,
    /// Claude Desktop's account rather than Claude Code's own.
    pub(crate) is_from_desktop: bool,
}

/// `cli` is who `~/.claude.json` names, `desktop` the account Claude Desktop recorded last.
/// Without a record, with a sign-in of Claude Code's own that names its account, or with a token
/// or key, it is whoever Claude Code names; otherwise Claude Desktop's latest.
pub(crate) fn effective(
    cli: Option<String>,
    login: CliLogin,
    desktop: Option<String>,
) -> Option<Identity> {
    let own = |email| Identity {
        email,
        is_from_desktop: false,
    };
    let Some(desktop) = desktop else {
        return cli.map(own);
    };
    match (login, cli) {
        (CliLogin::Configured, cli) => cli.map(own),
        (CliLogin::Stored, Some(cli)) => Some(own(cli)),
        (CliLogin::Stored | CliLogin::None, _) => Some(Identity {
            email: desktop,
            is_from_desktop: true,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLI: &str = "cli@example.com";
    const DESKTOP: &str = "desktop@example.com";

    fn decided(
        cli: Option<&str>,
        login: CliLogin,
        desktop: Option<&str>,
    ) -> Option<(String, bool)> {
        effective(cli.map(str::to_owned), login, desktop.map(str::to_owned))
            .map(|identity| (identity.email, identity.is_from_desktop))
    }

    #[test]
    fn without_a_record_of_claude_desktop_it_is_whoever_claude_code_names() {
        for login in [CliLogin::None, CliLogin::Configured, CliLogin::Stored] {
            assert_eq!(decided(None, login, None), None, "{login:?}");
            assert_eq!(
                decided(Some(CLI), login, None),
                Some((CLI.to_owned(), false)),
                "{login:?}"
            );
        }
    }

    #[test]
    fn claude_codes_own_sign_in_comes_before_claude_desktops() {
        assert_eq!(
            decided(Some(CLI), CliLogin::Stored, Some(DESKTOP)),
            Some((CLI.to_owned(), false))
        );
        assert_eq!(
            decided(None, CliLogin::Stored, Some(DESKTOP)),
            Some((DESKTOP.to_owned(), true)),
            "a sign-in that names nobody"
        );
    }

    #[test]
    fn with_nobody_signed_in_to_claude_code_it_is_claude_desktops_latest() {
        assert_eq!(
            decided(None, CliLogin::None, Some(DESKTOP)),
            Some((DESKTOP.to_owned(), true))
        );
        // What Claude Code copied from an account Claude Desktop since left.
        assert_eq!(
            decided(Some("earlier@example.com"), CliLogin::None, Some(DESKTOP)),
            Some((DESKTOP.to_owned(), true))
        );
    }

    #[test]
    fn a_long_lived_token_or_an_api_key_is_as_before() {
        assert_eq!(
            decided(Some(CLI), CliLogin::Configured, Some(DESKTOP)),
            Some((CLI.to_owned(), false))
        );
        assert_eq!(decided(None, CliLogin::Configured, Some(DESKTOP)), None);
    }
}
