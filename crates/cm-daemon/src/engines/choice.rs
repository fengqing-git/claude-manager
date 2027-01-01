//! What a session asks for, and what became of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use cm_instance::{EnginePlace, EngineStanding, KeyAnswer, PlaceSignIn, SignInKind, SignIns};
use cm_proto::{
    ApiError, ApiKeyAnswer, ClaudeEngine, ClaudeEngineStanding, ClaudeEngineState, ClaudeEngines,
    ClaudeOrganization, ClaudeSignInKind, DesktopSignIn, ErrorCode,
};

/// Whose sign-in a session's program works with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum SessionEngine {
    /// A terminal's `claude`, or a program of the daemon's own: Claude Code's own place, unless
    /// the account is set to 桌面版.
    #[default]
    Terminal,
    /// A conversation's: its own choice, else the account's setting.
    Conversation {
        choice: Option<ClaudeEngine>,
        /// What it last ran with: it goes on with that while it chose none.
        last: Option<ClaudeEngine>,
        used: EngineUse,
    },
}

impl SessionEngine {
    /// The session opens without Claude Manager's tools; `false` where nobody is told of it.
    pub(crate) fn lacks_tools(&self) -> bool {
        match self {
            Self::Terminal => false,
            Self::Conversation { used, .. } => {
                used.lacks_tools.store(true, Ordering::Release);
                true
            }
        }
    }
}

/// Where a session that started says which engine it got, and whether it lacks its tools.
#[derive(Debug, Clone, Default)]
pub(crate) struct EngineUse {
    used: Arc<OnceLock<Used>>,
    lacks_tools: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Used {
    pub(crate) engine: ClaudeEngine,
    /// In the second place: another sign-in than Claude Code's own.
    pub(crate) is_second: bool,
}

impl EngineUse {
    pub(crate) fn set(&self, engine: ClaudeEngine, is_second: bool) {
        let _ = self.used.set(Used { engine, is_second });
    }

    pub(crate) fn get(&self) -> Option<Used> {
        self.used.get().copied()
    }

    pub(crate) fn is_without_tools(&self) -> bool {
        self.lacks_tools.load(Ordering::Acquire)
    }
}

impl PartialEq for EngineUse {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for EngineUse {}

fn state(standing: &EngineStanding) -> ClaudeEngineState {
    let (state, email, authorized_as) = match standing {
        EngineStanding::Ready { email } => (ClaudeEngineStanding::Ready, email.clone(), None),
        EngineStanding::Ended { email } => (ClaudeEngineStanding::Ended, email.clone(), None),
        EngineStanding::NeedsAuthorization {
            email,
            authorized_as,
        } => (
            ClaudeEngineStanding::NeedsAuthorization,
            Some(email.clone()),
            authorized_as.clone(),
        ),
        EngineStanding::SignedOut => (ClaudeEngineStanding::SignedOut, None, None),
    };
    ClaudeEngineState {
        state,
        email,
        authorized_as,
        organization: None,
        sign_in_kind: None,
    }
}

fn kind_of(kind: SignInKind) -> ClaudeSignInKind {
    match kind {
        SignInKind::Api => ClaudeSignInKind::Api,
        SignInKind::Token => ClaudeSignInKind::Token,
        SignInKind::Unsure => ClaudeSignInKind::Unsure,
    }
}

/// What the person has yet to say, or said no to, of the key that is set for Claude Code: only
/// where that is what it works with, or could.
fn key_answer(place: &PlaceSignIn, is_ready: bool) -> Option<ApiKeyAnswer> {
    match place.key? {
        KeyAnswer::Unasked => {
            (is_ready && place.kind == Some(SignInKind::Api)).then_some(ApiKeyAnswer::Unasked)
        }
        KeyAnswer::Refused => (!is_ready).then_some(ApiKeyAnswer::Refused),
    }
}

/// The organization `place` recorded, when it is the one `standing` is signed in as.
fn organization(
    standing: &EngineStanding,
    place: Option<&PlaceSignIn>,
) -> Option<ClaudeOrganization> {
    let (EngineStanding::Ready { email } | EngineStanding::Ended { email }) = standing else {
        return None;
    };
    let place = place.filter(|place| place.email.is_some() && place.email == *email)?;
    let found = place.organization.as_ref()?;
    Some(ClaudeOrganization {
        id: found.id,
        name: found.name.clone(),
    })
}

/// What is known of a Claude Desktop that named no account: that nobody is signed in to it only
/// where it was never opened.
fn unnamed(sign_ins: &SignIns, desktop: &EngineStanding) -> Option<DesktopSignIn> {
    if *desktop != EngineStanding::SignedOut {
        None
    } else if sign_ins.desktop_uses_api {
        Some(DesktopSignIn::Api)
    } else {
        sign_ins.has_desktop.then_some(DesktopSignIn::Unsure)
    }
}

/// What 自動 comes to: Claude Code's own unless nobody is signed in to it. A sign-in that ended is
/// still the person's: 自動 never moves on to another account by itself.
pub(super) fn auto(
    cli: ClaudeEngineStanding,
    desktop: ClaudeEngineStanding,
) -> Option<ClaudeEngine> {
    match (cli, desktop) {
        (ClaudeEngineStanding::SignedOut, ClaudeEngineStanding::SignedOut) => None,
        (ClaudeEngineStanding::SignedOut, _) => Some(ClaudeEngine::Desktop),
        _ => Some(ClaudeEngine::Cli),
    }
}

/// What clients see of the account's sign-ins.
pub(crate) fn view(sign_ins: &SignIns) -> ClaudeEngines {
    let engines = sign_ins.engines();
    let (cli, desktop) = (state(&engines.cli), state(&engines.desktop));
    let desktop_place = match engines.desktop_place {
        EnginePlace::Own => Some(&sign_ins.cli),
        EnginePlace::Second => sign_ins.second.as_ref(),
    };
    let is_cli_ready = matches!(engines.cli, EngineStanding::Ready { .. });
    ClaudeEngines {
        auto: auto(cli.state, desktop.state),
        cli: ClaudeEngineState {
            organization: organization(&engines.cli, Some(&sign_ins.cli)),
            sign_in_kind: sign_ins.cli.kind.filter(|_| is_cli_ready).map(kind_of),
            ..cli
        },
        desktop: ClaudeEngineState {
            organization: organization(&engines.desktop, desktop_place),
            ..desktop
        },
        is_one_sign_in: engines.is_one_sign_in,
        second_email: sign_ins
            .second
            .as_ref()
            .and_then(|second| second.email.clone()),
        desktop_sign_in: unnamed(sign_ins, &engines.desktop),
        terminal_sign_in: sign_ins.terminal.filter(|_| !is_cli_ready).map(kind_of),
        api_key: key_answer(&sign_ins.cli, is_cli_ready),
    }
}

/// Why no conversation can start with `engine` as it stands; `None` when it can. Signing in again
/// is the app's to offer, not a terminal's.
pub(crate) fn refusal(
    engines: &ClaudeEngines,
    engine: ClaudeEngine,
    account: &str,
) -> Option<ApiError> {
    let state = engines.of(engine);
    let (code, what) = match state.state {
        ClaudeEngineStanding::Ready => return None,
        ClaudeEngineStanding::NeedsAuthorization => (
            ErrorCode::EngineNotAuthorized,
            "Claude Code is not authorized for the desktop account",
        ),
        ClaudeEngineStanding::Ended => (
            ErrorCode::EngineSignInEnded,
            "Claude Code's sign-in for that account ended",
        ),
        ClaudeEngineStanding::SignedOut => {
            (ErrorCode::EngineSignedOut, "nobody is signed in there")
        }
    };
    let mut error = ApiError::new(code, what)
        .with_param("engine", engine.as_str())
        .with_param("account", account);
    if let Some(email) = &state.email {
        error = error.with_param("email", email);
    }
    Some(error)
}

/// Whether a start failed for its engine: only a person can change that, so nothing retries it.
pub(crate) fn is_refusal(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::EngineNotAuthorized | ErrorCode::EngineSignedOut | ErrorCode::EngineSignInEnded
    )
}

#[cfg(test)]
mod tests {
    use cm_instance::{CliLogin, PlaceSignIn};

    use super::*;

    fn place(login: CliLogin, email: &str) -> PlaceSignIn {
        PlaceSignIn {
            login,
            email: Some(email.to_owned()),
            has_ended: false,
            kind: None,
            key: None,
            organization: None,
        }
    }

    fn seen(cli: PlaceSignIn, second: Option<PlaceSignIn>, desktop: Option<&str>) -> ClaudeEngines {
        view(&SignIns {
            cli,
            second,
            desktop: desktop.map(str::to_owned),
            ..SignIns::default()
        })
    }

    #[test]
    fn nobody_is_said_to_be_signed_in_to_claude_desktop_only_where_it_was_never_opened() {
        let known = |desktop: Option<&str>, desktop_uses_api, has_desktop| {
            let engines = view(&SignIns {
                desktop: desktop.map(str::to_owned),
                desktop_uses_api,
                has_desktop,
                ..SignIns::default()
            });
            (engines.desktop.state, engines.desktop_sign_in)
        };
        let out = ClaudeEngineStanding::SignedOut;
        let (api, unsure) = (Some(DesktopSignIn::Api), Some(DesktopSignIn::Unsure));
        assert_eq!(known(None, false, false), (out, None));
        assert_eq!(known(None, false, true), (out, unsure));
        assert_eq!(known(None, true, true), (out, api));
        assert_eq!(
            known(Some("desk@example.com"), true, true),
            (ClaudeEngineStanding::NeedsAuthorization, None),
            "the account it named says more"
        );
    }

    #[test]
    fn what_claude_code_works_with_instead_of_an_account_is_said_and_starts() {
        for (kind, said) in [
            (SignInKind::Api, ClaudeSignInKind::Api),
            (SignInKind::Token, ClaudeSignInKind::Token),
        ] {
            let ended = PlaceSignIn {
                kind: Some(kind),
                has_ended: true,
                ..place(CliLogin::Stored, "cli@example.com")
            };
            let engines = seen(ended.clone(), None, None);
            assert_eq!(engines.cli.state, ClaudeEngineStanding::Ready);
            assert_eq!(engines.cli.sign_in_kind, Some(said));
            assert_eq!(engines.cli.email, None, "not whom it works as");
            assert_eq!(engines.auto, Some(ClaudeEngine::Cli));
            assert_eq!(refusal(&engines, ClaudeEngine::Cli, "claude1"), None);
            // The key is taken away.
            let after = seen(
                PlaceSignIn {
                    kind: None,
                    ..ended
                },
                None,
                None,
            );
            assert_eq!(after.cli.state, ClaudeEngineStanding::Ended);
            assert_eq!(after.cli.sign_in_kind, None);
            let error = refusal(&after, ClaudeEngine::Cli, "claude1").unwrap();
            assert_eq!(error.code, ErrorCode::EngineSignInEnded);
        }
        let account = seen(place(CliLogin::Stored, "cli@example.com"), None, None);
        assert_eq!(account.cli.sign_in_kind, None);
    }

    /// Whoever's account it was, and whether anybody was ever signed in there.
    #[test]
    fn a_key_nobody_was_asked_about_starts_and_one_turned_down_does_not() {
        let ended = PlaceSignIn {
            has_ended: true,
            ..place(CliLogin::Stored, "cli@example.com")
        };
        let over = (ClaudeEngineStanding::Ended, ErrorCode::EngineSignInEnded);
        let out = (ClaudeEngineStanding::SignedOut, ErrorCode::EngineSignedOut);
        for (before, (state, code)) in [(ended, over), (PlaceSignIn::default(), out)] {
            let unasked = seen(
                PlaceSignIn {
                    kind: Some(SignInKind::Api),
                    key: Some(KeyAnswer::Unasked),
                    ..before.clone()
                },
                None,
                None,
            );
            assert_eq!(unasked.api_key, Some(ApiKeyAnswer::Unasked));
            assert_eq!(unasked.cli.state, ClaudeEngineStanding::Ready);
            assert_eq!(unasked.cli.sign_in_kind, Some(ClaudeSignInKind::Api));
            assert_eq!(refusal(&unasked, ClaudeEngine::Cli, "claude1"), None);
            let refused = PlaceSignIn {
                key: Some(KeyAnswer::Refused),
                ..before
            };
            let without = seen(refused.clone(), None, None);
            assert_eq!(without.api_key, Some(ApiKeyAnswer::Refused));
            assert_eq!(without.cli.state, state);
            let error = refusal(&without, ClaudeEngine::Cli, "claude1").unwrap();
            assert_eq!(error.code, code);
            // Turned down, but it has a token to work with.
            let token = PlaceSignIn {
                kind: Some(SignInKind::Token),
                ..refused
            };
            assert_eq!(seen(token, None, None).api_key, None);
        }
        let account = PlaceSignIn {
            key: Some(KeyAnswer::Refused),
            ..place(CliLogin::Stored, "cli@example.com")
        };
        assert_eq!(seen(account, None, None).api_key, None, "it works");
    }

    #[test]
    fn what_a_terminal_alone_sees_is_said_and_starts_nothing() {
        let with = |cli| {
            view(&SignIns {
                cli,
                terminal: Some(SignInKind::Api),
                ..SignIns::default()
            })
        };
        let out = with(PlaceSignIn::default());
        assert_eq!(out.terminal_sign_in, Some(ClaudeSignInKind::Api));
        assert_eq!(
            (out.cli.state, out.auto),
            (ClaudeEngineStanding::SignedOut, None)
        );
        assert!(refusal(&out, ClaudeEngine::Cli, "claude1").is_some());
        let account = with(place(CliLogin::Stored, "cli@example.com"));
        assert_eq!(account.terminal_sign_in, None, "conversations work");
    }

    #[test]
    fn each_sign_in_shows_the_organization_its_place_recorded() {
        let acme = cm_instance::SignInOrganization {
            id: uuid::Uuid::from_u128(1),
            name: Some("Acme".to_owned()),
        };
        let with = |email| PlaceSignIn {
            organization: Some(acme.clone()),
            ..place(CliLogin::Stored, email)
        };
        let both = seen(
            with("cli@example.com"),
            Some(with("desk@example.com")),
            Some("desk@example.com"),
        );
        let shown = Some(ClaudeOrganization {
            id: acme.id,
            name: acme.name.clone(),
        });
        assert_eq!(both.cli.organization, shown);
        assert_eq!(both.desktop.organization, shown);
        let unauthorized = seen(with("cli@example.com"), None, Some("desk@example.com"));
        assert_eq!(unauthorized.cli.organization, shown);
        assert_eq!(unauthorized.desktop.organization, None);
    }

    #[test]
    fn auto_is_the_one_that_is_signed_in_and_the_cli_of_two() {
        let cli = place(CliLogin::Stored, "cli@example.com");
        assert_eq!(seen(cli.clone(), None, None).auto, Some(ClaudeEngine::Cli));
        assert_eq!(
            seen(cli.clone(), None, Some("desk@example.com")).auto,
            Some(ClaudeEngine::Cli)
        );
        assert_eq!(
            seen(PlaceSignIn::default(), None, Some("desk@example.com")).auto,
            Some(ClaudeEngine::Desktop)
        );
        assert_eq!(seen(PlaceSignIn::default(), None, None).auto, None);
        let ended = PlaceSignIn {
            has_ended: true,
            ..cli
        };
        let after = seen(
            ended,
            Some(place(CliLogin::Stored, "desk@example.com")),
            Some("desk@example.com"),
        );
        assert_eq!(
            after.auto,
            Some(ClaudeEngine::Cli),
            "an ended sign-in never moves work to another account"
        );
    }

    #[test]
    fn what_cannot_start_says_why_and_for_whom() {
        let both = seen(
            place(CliLogin::Stored, "cli@example.com"),
            None,
            Some("desk@example.com"),
        );
        assert_eq!(refusal(&both, ClaudeEngine::Cli, "claude1"), None);
        let error = refusal(&both, ClaudeEngine::Desktop, "claude1").unwrap();
        assert_eq!(error.code, ErrorCode::EngineNotAuthorized);
        assert_eq!(error.param("email"), Some("desk@example.com"));
        assert_eq!(error.param("account"), Some("claude1"));
        assert!(is_refusal(error.code));
        let nobody = seen(PlaceSignIn::default(), None, None);
        for engine in ClaudeEngine::ALL {
            let error = refusal(&nobody, engine, "claude1").unwrap();
            assert_eq!(error.code, ErrorCode::EngineSignedOut);
            assert_eq!(error.param("engine"), Some(engine.as_str()));
            assert_eq!(error.param("email"), None);
        }
        let ended = seen(
            PlaceSignIn {
                has_ended: true,
                ..place(CliLogin::Stored, "cli@example.com")
            },
            Some(PlaceSignIn {
                has_ended: true,
                ..place(CliLogin::Stored, "desk@example.com")
            }),
            Some("desk@example.com"),
        );
        for engine in ClaudeEngine::ALL {
            let error = refusal(&ended, engine, "claude1").unwrap();
            assert_eq!(error.code, ErrorCode::EngineSignInEnded);
            assert!(error.param("email").is_some());
        }
        assert!(!is_refusal(ErrorCode::ClaudeNotInstalled));
    }
}
