//! Which engine a session starts with, decided in the running Linux just before it does: what
//! was read before may be old, and a sign-in that is not Claude Desktop's account is never used
//! as its engine.

use cm_instance::{InstanceError, InstanceRuntime};
use cm_model::{ClaudeEngineSetting, Instance};
use cm_proto::{
    ApiError, ApiKeyAnswer, ClaudeEngine, ClaudeEngineStanding, ClaudeEngines, ErrorCode,
};

use super::choice::SessionEngine;
use super::reading::Reading;

/// What a session starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EngineLaunch {
    pub(crate) env: Vec<(String, String)>,
    /// Read from Linux just now, for whoever shows it.
    pub(crate) seen: Option<ClaudeEngines>,
    /// A conversation, which nobody can take through Claude Code's first screens, with a sign-in
    /// of Claude Code's own that works.
    pub(crate) is_own_conversation: bool,
}

/// What a `claude` session asks for; `None` starts as ever, with nothing looked at.
fn wanted(engine: &SessionEngine, setting: ClaudeEngineSetting) -> Option<Wanted> {
    match engine {
        SessionEngine::Terminal if setting == ClaudeEngineSetting::Desktop => Some(Wanted::Desktop),
        SessionEngine::Terminal => None,
        SessionEngine::Conversation { choice, last, .. } => Some(match (choice, last, setting) {
            (Some(ClaudeEngine::Desktop), ..) => Wanted::Desktop,
            (Some(ClaudeEngine::Cli), ..) => Wanted::Cli,
            (None, Some(last), _) => Wanted::Last(*last),
            (None, None, ClaudeEngineSetting::Desktop) => Wanted::Desktop,
            (None, None, ClaudeEngineSetting::Cli) => Wanted::Cli,
            (None, None, ClaudeEngineSetting::Auto) => Wanted::Auto,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Cli,
    Desktop,
    Auto,
    /// What the conversation last ran with.
    Last(ClaudeEngine),
}

impl Wanted {
    fn is_desktop(self) -> bool {
        matches!(self, Self::Desktop | Self::Last(ClaudeEngine::Desktop))
    }
}

/// What was last read is enough for Claude Code's own sign-in, which needs nothing of its own. A
/// key it has yet to ask about may have been turned down since.
fn is_settled(wanted: Wanted, last: Option<&ClaudeEngines>) -> bool {
    !wanted.is_desktop()
        && last.is_some_and(|last| {
            last.cli.state == ClaudeEngineStanding::Ready
                && last.api_key != Some(ApiKeyAnswer::Unasked)
                && (wanted != Wanted::Auto || last.auto == Some(ClaudeEngine::Cli))
        })
}

/// The engine `request` starts with and what its `claude` gets for it. `last` is what was read
/// of the account before, `read` reads it now; `cwd` is the session's folder inside Linux. `is_unverified`:
/// Claude Code's own sign-in may be nobody's who may use it.
#[expect(clippy::too_many_arguments, reason = "one place decides by all of it")]
pub(crate) async fn decide(
    runtime: &InstanceRuntime,
    read: impl Future<Output = Result<Reading, InstanceError>>,
    instance: &Instance,
    engine: &SessionEngine,
    is_session: bool,
    cwd: Option<&str>,
    last: Option<&ClaudeEngines>,
    is_unverified: bool,
) -> Result<EngineLaunch, ApiError> {
    let Some(wanted) = wanted(engine, instance.engine) else {
        return Ok(EngineLaunch::default());
    };
    let is_strict = is_session;
    if is_settled(wanted, last) {
        use_engine(engine, ClaudeEngine::Cli, false);
        return Ok(EngineLaunch {
            is_own_conversation: is_strict,
            ..EngineLaunch::default()
        });
    }
    let account = instance.command();
    let reading = match read.await {
        Ok(reading) => reading,
        // Its own sign-in starts as ever; only another one has to be sure.
        Err(error) if !wanted.is_desktop() && !is_unverified => {
            tracing::warn!(instance = %instance.id, error = %crate::errors::Chain(&error), "could not read the account's sign-ins; Claude Code starts with its own");
            use_engine(engine, ClaudeEngine::Cli, false);
            return Ok(EngineLaunch::default());
        }
        Err(error) => return Err(failed(&error)),
    };
    let picked = pick(wanted, &reading.engines);
    if let Some(error) = reading.refusal(picked, &account) {
        return if is_strict {
            Err(error)
        } else {
            Ok(EngineLaunch {
                seen: Some(reading.engines),
                ..EngineLaunch::default()
            })
        };
    }
    let env = match picked {
        ClaudeEngine::Cli => Vec::new(),
        ClaudeEngine::Desktop => desktop(runtime, &reading, cwd, &account).await?,
    };
    let is_second = !env.is_empty();
    use_engine(engine, picked, is_second);
    Ok(EngineLaunch {
        is_own_conversation: is_strict && works_in_own_place(picked, is_second, &reading.engines),
        env,
        seen: Some(reading.engines),
    })
}

fn pick(wanted: Wanted, engines: &ClaudeEngines) -> ClaudeEngine {
    match wanted {
        Wanted::Cli => ClaudeEngine::Cli,
        Wanted::Desktop => ClaudeEngine::Desktop,
        Wanted::Auto => engines.auto.unwrap_or(ClaudeEngine::Cli),
        Wanted::Last(last) => engines.goes_on_with(last),
    }
}

/// Claude Desktop's account may be the one Claude Code itself is signed in with. Where Claude Code
/// did not say what it works with, its own may have ended.
fn works_in_own_place(picked: ClaudeEngine, is_second: bool, engines: &ClaudeEngines) -> bool {
    !is_second
        && (picked == ClaudeEngine::Desktop || engines.cli.state == ClaudeEngineStanding::Ready)
}

/// Claude Code's own word that the place is signed in as Claude Desktop's account: a key or a
/// token set for the whole Linux would come before it, and is not that account's.
async fn desktop(
    runtime: &InstanceRuntime,
    reading: &Reading,
    cwd: Option<&str>,
    account: &str,
) -> Result<Vec<(String, String)>, ApiError> {
    let engines = &reading.engines;
    let ready = runtime
        .prepare_engine_place(reading.desktop_place, cwd, true)
        .await
        .map_err(|error| failed(&error))?;
    let signed_in = ready.signed_in.unwrap_or_default();
    let is_desktops = signed_in.is_signed_in
        && signed_in.email.as_deref().is_some_and(|email| {
            engines
                .desktop
                .email
                .as_deref()
                .is_some_and(|desktop| is_same_email(email, desktop))
        });
    if is_desktops {
        return Ok(ready.env);
    }
    let email = engines.desktop.email.as_deref();
    let error = if signed_in.has_key {
        key_comes_first(email)
    } else {
        not_desktops(
            email,
            "Claude Code says it would work with something else than the desktop account there",
        )
    };
    Err(error.with_param("account", account))
}

/// A key or a token set for the whole Linux comes before any account.
pub(crate) fn key_comes_first(email: Option<&str>) -> ApiError {
    not_desktops(
        email,
        "a key or a token set in this Linux comes before the desktop account",
    )
    .with_param("reason", "key")
}

fn not_desktops(email: Option<&str>, why: &str) -> ApiError {
    let error = ApiError::new(ErrorCode::EngineNotAuthorized, why)
        .with_param("engine", ClaudeEngine::Desktop.as_str());
    match email {
        Some(email) => error.with_param("email", email),
        None => error,
    }
}

pub(crate) fn is_same_email(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

fn use_engine(engine: &SessionEngine, used: ClaudeEngine, is_second: bool) {
    if let SessionEngine::Conversation { used: cell, .. } = engine {
        cell.set(used, is_second);
    }
}

pub(crate) fn failed(error: &InstanceError) -> ApiError {
    if let Some(reason) = unmakeable(error) {
        return ApiError::new(ErrorCode::EngineNotAuthorized, error.to_string())
            .with_param("engine", ClaudeEngine::Desktop.as_str())
            .with_param("reason", reason);
    }
    ApiError::internal(format!(
        "the account's sign-ins could not be read: {}",
        crate::errors::Chain(error)
    ))
}

/// Why the second place cannot be made in this Linux, where a person can mend it.
fn unmakeable(error: &InstanceError) -> Option<&'static str> {
    match error {
        InstanceError::GuestCommand { detail, .. } => match detail.as_str() {
            cm_instance::OWN_IS_A_LINK => Some("link"),
            cm_instance::TAKEN => Some("taken"),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::{CliLogin, PlaceSignIn, SignIns};
    use cm_proto::ClaudeEngineState;

    use super::*;

    fn engines(cli: ClaudeEngineStanding, auto: Option<ClaudeEngine>) -> ClaudeEngines {
        let state = |state| ClaudeEngineState {
            state,
            email: None,
            authorized_as: None,
            organization: None,
            sign_in_kind: None,
        };
        ClaudeEngines {
            cli: state(cli),
            desktop: state(ClaudeEngineStanding::SignedOut),
            auto,
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in: None,
            terminal_sign_in: None,
            api_key: None,
        }
    }

    fn conversation(choice: Option<ClaudeEngine>) -> SessionEngine {
        SessionEngine::Conversation {
            choice,
            last: None,
            used: Default::default(),
        }
    }

    #[test]
    fn a_terminal_keeps_claude_codes_own_unless_the_account_says_desktop() {
        for setting in [ClaudeEngineSetting::Auto, ClaudeEngineSetting::Cli] {
            assert_eq!(wanted(&SessionEngine::Terminal, setting), None);
        }
        assert_eq!(
            wanted(&SessionEngine::Terminal, ClaudeEngineSetting::Desktop),
            Some(Wanted::Desktop)
        );
    }

    #[test]
    fn a_conversations_choice_comes_before_the_accounts_setting() {
        assert_eq!(
            wanted(
                &conversation(Some(ClaudeEngine::Cli)),
                ClaudeEngineSetting::Desktop
            ),
            Some(Wanted::Cli)
        );
        assert_eq!(
            wanted(&conversation(None), ClaudeEngineSetting::Desktop),
            Some(Wanted::Desktop)
        );
        assert_eq!(
            wanted(&conversation(None), ClaudeEngineSetting::Auto),
            Some(Wanted::Auto)
        );
    }

    #[test]
    fn a_conversation_goes_on_with_what_it_last_ran_with() {
        let last = |choice, last| SessionEngine::Conversation {
            choice,
            last: Some(last),
            used: Default::default(),
        };
        for setting in [
            ClaudeEngineSetting::Auto,
            ClaudeEngineSetting::Cli,
            ClaudeEngineSetting::Desktop,
        ] {
            for engine in ClaudeEngine::ALL {
                assert_eq!(
                    wanted(&last(None, engine), setting),
                    Some(Wanted::Last(engine))
                );
            }
            assert_eq!(
                wanted(
                    &last(Some(ClaudeEngine::Desktop), ClaudeEngine::Cli),
                    setting
                ),
                Some(Wanted::Desktop),
                "an explicit choice comes first"
            );
        }
    }

    #[test]
    fn only_claude_codes_own_sign_in_is_taken_from_what_was_read_before() {
        let ready = engines(ClaudeEngineStanding::Ready, Some(ClaudeEngine::Cli));
        assert!(is_settled(Wanted::Cli, Some(&ready)));
        assert!(is_settled(Wanted::Auto, Some(&ready)));
        assert!(is_settled(Wanted::Last(ClaudeEngine::Cli), Some(&ready)));
        assert!(!is_settled(
            Wanted::Last(ClaudeEngine::Desktop),
            Some(&ready)
        ));
        assert!(!is_settled(Wanted::Desktop, Some(&ready)));
        assert!(!is_settled(Wanted::Auto, None));
        for standing in [ClaudeEngineStanding::SignedOut, ClaudeEngineStanding::Ended] {
            let other = engines(standing, Some(ClaudeEngine::Cli));
            assert!(!is_settled(Wanted::Cli, Some(&other)), "{standing:?}");
        }
        // Claude Code asks about its key as it starts, and the person may say no.
        let unasked = ClaudeEngines {
            api_key: Some(ApiKeyAnswer::Unasked),
            ..ready
        };
        for wanted in [Wanted::Cli, Wanted::Auto, Wanted::Last(ClaudeEngine::Cli)] {
            assert!(!is_settled(wanted, Some(&unasked)), "{wanted:?}");
        }
    }

    #[test]
    fn a_sign_in_that_works_in_claude_codes_own_place_is_told_from_the_others() {
        let ready = engines(ClaudeEngineStanding::Ready, Some(ClaudeEngine::Cli));
        let ended = engines(ClaudeEngineStanding::Ended, Some(ClaudeEngine::Cli));
        assert!(works_in_own_place(ClaudeEngine::Cli, false, &ready));
        assert!(!works_in_own_place(ClaudeEngine::Cli, false, &ended));
        for engines in [&ready, &ended] {
            assert!(works_in_own_place(ClaudeEngine::Desktop, false, engines));
            assert!(!works_in_own_place(ClaudeEngine::Desktop, true, engines));
        }
    }

    /// Its Linux was too busy for Claude Code to say that it works with a key.
    #[test]
    fn a_late_answer_refuses_no_conversation_that_could_start() {
        let sign_ins = SignIns {
            cli: PlaceSignIn {
                login: CliLogin::Stored,
                has_ended: true,
                ..PlaceSignIn::default()
            },
            is_unanswered: true,
            ..SignIns::default()
        };
        let ready = engines(ClaudeEngineStanding::Ready, Some(ClaudeEngine::Cli));
        let ended = engines(ClaudeEngineStanding::Ended, Some(ClaudeEngine::Cli));
        let answered = SignIns {
            is_unanswered: false,
            ..sign_ins.clone()
        };
        for wanted in [Wanted::Cli, Wanted::Auto, Wanted::Last(ClaudeEngine::Cli)] {
            for last in [None, Some(&ready), Some(&ended)] {
                for (sign_ins, is_refused) in [(&sign_ins, false), (&answered, true)] {
                    let reading = Reading::new(sign_ins, last);
                    let picked = pick(wanted, &reading.engines);
                    assert_eq!(picked, ClaudeEngine::Cli, "{wanted:?}");
                    assert_eq!(
                        reading.refusal(picked, "claude1").is_some(),
                        is_refused,
                        "{wanted:?} {last:?}"
                    );
                }
            }
        }
    }
}
