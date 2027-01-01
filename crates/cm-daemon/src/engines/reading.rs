//! What is said of an account's sign-ins once they were read. Where Claude Code did not say what it
//! works with (`SignIns::is_unanswered`: Linux was too busy, say), what was said of it before stands:
//! nobody hears that a sign-in ended because an answer came late. An account that signed out since
//! is no longer said to be signed in: its sign-in is in a file, and gone.

use cm_instance::{CliLogin, EnginePlace, SignIns};
use cm_proto::{
    ApiError, ClaudeEngine, ClaudeEngineStanding, ClaudeEngineState, ClaudeEngines,
    ClaudeSignInKind,
};

use super::choice::{auto, refusal, view};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) engines: ClaudeEngines,
    /// Where Claude Desktop's account is signed in, or would be.
    pub(crate) desktop_place: EnginePlace,
    /// Something is set that Claude Code may well work with, whatever `engines` still says of it.
    may_work: bool,
}

impl Reading {
    /// `last` is what was said before this reading.
    pub(crate) fn new(sign_ins: &SignIns, last: Option<&ClaudeEngines>) -> Self {
        let seen = view(sign_ins);
        Self {
            desktop_place: sign_ins.engines().desktop_place,
            may_work: sign_ins.is_unanswered,
            engines: if sign_ins.is_unanswered {
                with_last(seen, last, sign_ins.cli.login == CliLogin::Stored)
            } else {
                seen
            },
        }
    }

    /// Why no conversation can start with `engine`. Without an answer none is refused Claude Code's
    /// own: it says itself what it lacks.
    pub(crate) fn refusal(&self, engine: ClaudeEngine, account: &str) -> Option<ApiError> {
        if self.may_work && engine == ClaudeEngine::Cli {
            return None;
        }
        refusal(&self.engines, engine, account)
    }
}

fn is_ready(engines: &ClaudeEngines) -> bool {
    engines.cli.state == ClaudeEngineStanding::Ready
}

/// It was an account's sign-in, which may have ended, rather than a key or a token.
fn is_of_account(cli: &ClaudeEngineState) -> bool {
    cli.state != ClaudeEngineStanding::SignedOut && cli.sign_in_kind.is_none()
}

/// `seen` without an answer, with Claude Code's own as `last` had it. The rest is in files, and
/// needs no answer. `is_stored`: Claude Code still holds a sign-in.
fn with_last(seen: ClaudeEngines, last: Option<&ClaudeEngines>, is_stored: bool) -> ClaudeEngines {
    // The sign-in it holds works, beside a key or not.
    let is_sure = is_ready(&seen) && seen.cli.sign_in_kind.is_none();
    let last = last.filter(|last| is_stored || !is_of_account(&last.cli));
    let (cli, api_key, terminal) = match last {
        Some(last) if !is_sure || last.cli.sign_in_kind.is_some() => {
            (last.cli.clone(), last.api_key, last.terminal_sign_in)
        }
        // Not with the address `seen` may have: without a sign-in it is a copy of Claude Desktop's.
        None if !is_sure => (something(), None, None),
        _ => return seen,
    };
    let terminal = seen.terminal_sign_in.or(terminal);
    ClaudeEngines {
        auto: auto(cli.state, seen.desktop.state),
        terminal_sign_in: terminal.filter(|_| cli.state != ClaudeEngineStanding::Ready),
        cli,
        api_key,
        ..seen
    }
}

/// Something is set for Claude Code to work with, and nothing was ever read of what it is.
fn something() -> ClaudeEngineState {
    ClaudeEngineState {
        state: ClaudeEngineStanding::Ready,
        email: None,
        authorized_as: None,
        organization: None,
        sign_in_kind: Some(ClaudeSignInKind::Unsure),
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::{KeyAnswer, PlaceSignIn, SignInKind};
    use cm_proto::{ApiKeyAnswer, ErrorCode};

    use super::*;

    const CLI: &str = "cli@example.com";
    const DESK: &str = "desk@example.com";

    /// A sign-in Claude Code holds, and what it works with before that.
    fn stored(kind: Option<SignInKind>, has_ended: bool) -> SignIns {
        SignIns {
            cli: PlaceSignIn {
                login: CliLogin::Stored,
                kind,
                email: Some(CLI.to_owned()),
                has_ended,
                ..PlaceSignIn::default()
            },
            ..SignIns::default()
        }
    }

    /// Nothing is stored, and Claude Code did not say whether it works with something else.
    fn unsaid() -> SignIns {
        unanswered(SignIns {
            cli: PlaceSignIn {
                login: CliLogin::Configured,
                kind: Some(SignInKind::Unsure),
                ..PlaceSignIn::default()
            },
            ..SignIns::default()
        })
    }

    fn unanswered(sign_ins: SignIns) -> SignIns {
        SignIns {
            is_unanswered: true,
            ..sign_ins
        }
    }

    fn read(sign_ins: &SignIns, last: Option<&ClaudeEngines>) -> ClaudeEngines {
        Reading::new(sign_ins, last).engines
    }

    fn refused(reading: &Reading, engine: ClaudeEngine) -> Option<ErrorCode> {
        reading.refusal(engine, "claude1").map(|error| error.code)
    }

    #[test]
    fn a_late_answer_ends_no_sign_in_and_the_next_one_counts() {
        let ended = stored(None, true);
        for kind in [Some(SignInKind::Api), Some(SignInKind::Token), None] {
            let before = view(&stored(kind, kind.is_some()));
            let late = Reading::new(&unanswered(ended.clone()), Some(&before));
            assert_eq!(late.engines, before, "{kind:?}");
            assert_eq!(refused(&late, ClaudeEngine::Cli), None, "{kind:?}");
            let next = Reading::new(&ended, Some(&late.engines));
            assert_eq!(next.engines, view(&ended), "{kind:?}");
            assert_eq!(
                refused(&next, ClaudeEngine::Cli),
                Some(ErrorCode::EngineSignInEnded)
            );
        }
    }

    #[test]
    fn what_was_known_to_have_ended_stays_so_with_its_reason() {
        let mut refusing = stored(None, true);
        refusing.cli.key = Some(KeyAnswer::Refused);
        let before = view(&refusing);
        assert_eq!(before.api_key, Some(ApiKeyAnswer::Refused));
        let late = Reading::new(&unanswered(stored(None, true)), Some(&before));
        assert_eq!(late.engines, before);
        // The person may have written a token since: a conversation tries.
        assert_eq!(refused(&late, ClaudeEngine::Cli), None);
    }

    #[test]
    fn a_sign_in_that_works_needs_no_answer() {
        let working = unanswered(stored(None, false));
        let signed_in = view(&stored(None, false));
        assert_eq!(read(&working, None), signed_in);
        assert_eq!(read(&working, Some(&view(&stored(None, true)))), signed_in);
        // It works with the key as far as anybody knows.
        let keyed = view(&stored(Some(SignInKind::Api), false));
        assert_eq!(read(&working, Some(&keyed)), keyed);
    }

    #[test]
    fn with_nothing_said_before_something_that_is_set_is_tried() {
        let first = Reading::new(&unanswered(stored(None, true)), None);
        assert_eq!(first.engines.cli, something());
        assert_eq!(first.engines.auto, Some(ClaudeEngine::Cli));
        assert_eq!(refused(&first, ClaudeEngine::Cli), None);
        assert_eq!(read(&unsaid(), None), view(&unsaid()));
        // Whoever has no key is never asked: that is an answer.
        let ended = Reading::new(&stored(None, true), None);
        assert_eq!(ended.engines.cli.state, ClaudeEngineStanding::Ended);
    }

    #[test]
    fn nobody_is_signed_out_or_in_by_a_late_answer() {
        let desktop = |sign_ins: SignIns| SignIns {
            desktop: Some(DESK.to_owned()),
            second: Some(PlaceSignIn {
                login: CliLogin::Stored,
                email: Some(DESK.to_owned()),
                ..PlaceSignIn::default()
            }),
            ..sign_ins
        };
        let before = view(&desktop(SignIns::default()));
        assert_eq!(before.auto, Some(ClaudeEngine::Desktop));
        let late = Reading::new(&desktop(unsaid()), Some(&before));
        assert_eq!(late.engines, before);
        assert_eq!(refused(&late, ClaudeEngine::Desktop), None);
        let api = view(&stored(Some(SignInKind::Api), true));
        assert_eq!(read(&unsaid(), Some(&api)), api);
    }

    #[test]
    fn an_account_that_signed_out_is_said_no_more_though_the_answer_is_late() {
        let mut copied = unsaid();
        copied.cli.email = Some(CLI.to_owned());
        let mut refusing = stored(None, true);
        refusing.cli.key = Some(KeyAnswer::Refused);
        for before in [stored(None, false), stored(None, true), refusing] {
            let before = view(&before);
            assert_eq!(before.cli.email.as_deref(), Some(CLI));
            for now in [unsaid(), copied.clone()] {
                let late = Reading::new(&now, Some(&before));
                assert_eq!(late.engines.cli, something(), "{before:?}");
                assert_eq!(late.engines.api_key, None);
                assert_eq!(refused(&late, ClaudeEngine::Cli), None);
                assert_eq!(read(&now, Some(&late.engines)), late.engines);
                let answered = read(&SignIns::default(), Some(&late.engines));
                assert_eq!(answered.cli.state, ClaudeEngineStanding::SignedOut);
            }
            let still_there = unanswered(stored(None, true));
            assert_eq!(read(&still_there, Some(&before)), before);
        }
        assert_eq!(read(&copied, None).cli, something());
    }

    #[test]
    fn what_works_without_an_account_stands_with_nothing_stored() {
        for kind in [SignInKind::Api, SignInKind::Token] {
            for has_ended in [false, true] {
                let before = view(&stored(Some(kind), has_ended));
                assert_eq!(read(&unsaid(), Some(&before)), before, "{kind:?}");
            }
        }
    }

    #[test]
    fn what_needs_no_answer_is_as_it_is_now() {
        let before = view(&stored(Some(SignInKind::Api), true));
        let late = unanswered(SignIns {
            desktop: Some(DESK.to_owned()),
            terminal: Some(SignInKind::Token),
            ..stored(None, true)
        });
        let found = read(&late, Some(&before));
        assert_eq!(found.cli, before.cli);
        assert_eq!(
            found.desktop.state,
            ClaudeEngineStanding::NeedsAuthorization
        );
        assert_eq!(found.terminal_sign_in, None, "conversations work");
        let signed_out = view(&SignIns {
            terminal: Some(SignInKind::Api),
            ..SignIns::default()
        });
        assert_eq!(read(&unsaid(), Some(&signed_out)), signed_out);
        assert_eq!(
            read(&late, Some(&signed_out)).terminal_sign_in,
            Some(ClaudeSignInKind::Token)
        );
    }
}
