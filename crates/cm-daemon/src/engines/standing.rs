//! How an account's engine stands by what was last read of it, for whoever decides ahead of a
//! start (協作): the start itself looks again (`launch`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use cm_model::ClaudeEngineSetting;
use cm_proto::{ClaudeEngine, ClaudeEngineStanding, CrewProblem, ErrorCode, InstanceStatus};

use crate::instance::InstanceHandle;

/// The account's setting, shared by its actor and its handles.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedSetting(Arc<AtomicU8>);

impl SharedSetting {
    pub(crate) fn set(&self, setting: ClaudeEngineSetting) {
        let number = match setting {
            ClaudeEngineSetting::Auto => 0,
            ClaudeEngineSetting::Cli => 1,
            ClaudeEngineSetting::Desktop => 2,
        };
        self.0.store(number, Ordering::Release);
    }

    pub(crate) fn get(&self) -> ClaudeEngineSetting {
        match self.0.load(Ordering::Acquire) {
            1 => ClaudeEngineSetting::Cli,
            2 => ClaudeEngineSetting::Desktop,
            _ => ClaudeEngineSetting::Auto,
        }
    }
}

/// What a choice comes to in an account now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    pub(crate) engine: ClaudeEngine,
    /// It is another sign-in than Claude Code's own: limits and troubles are its own.
    pub(crate) is_second: bool,
    /// As last read, when it was.
    pub(crate) state: Option<ClaudeEngineStanding>,
    /// What keeps it from working, when that is known.
    pub(crate) problem: Option<CrewProblem>,
}

pub(crate) fn standing(
    status: &InstanceStatus,
    setting: ClaudeEngineSetting,
    choice: Option<ClaudeEngine>,
) -> Standing {
    let Some(engines) = status.engines.as_deref() else {
        let engine = choice.unwrap_or(match setting {
            ClaudeEngineSetting::Desktop => ClaudeEngine::Desktop,
            ClaudeEngineSetting::Auto | ClaudeEngineSetting::Cli => ClaudeEngine::Cli,
        });
        return Standing {
            engine,
            is_second: engine == ClaudeEngine::Desktop,
            state: None,
            problem: (engine == ClaudeEngine::Cli && status.sign_in_ended)
                .then_some(CrewProblem::SignedOut),
        };
    };
    let engine = engines.resolve(choice, setting);
    let problem = match (engine, engines.of(engine).state) {
        (_, ClaudeEngineStanding::NeedsAuthorization) => Some(CrewProblem::NeedsAuthorization),
        (_, ClaudeEngineStanding::Ended | ClaudeEngineStanding::SignedOut) => {
            Some(CrewProblem::SignedOut)
        }
        // Read a moment apart; with a key it matters to nobody that the account's ended.
        (ClaudeEngine::Cli, ClaudeEngineStanding::Ready)
            if status.sign_in_ended && engines.cli.sign_in_kind.is_none() =>
        {
            Some(CrewProblem::SignedOut)
        }
        (_, ClaudeEngineStanding::Ready) => None,
    };
    Standing {
        engine,
        is_second: engine == ClaudeEngine::Desktop && !engines.is_one_sign_in,
        state: Some(engines.of(engine).state),
        problem,
    }
}

impl InstanceHandle {
    pub(crate) fn engine_standing(&self, choice: Option<ClaudeEngine>) -> Standing {
        self.with_status(|status| standing(status, self.engine_setting(), choice))
    }
}

/// What a start refused for its engine (`choice::refusal`) is to 協作.
pub(crate) fn problem_of(code: ErrorCode) -> Option<CrewProblem> {
    match code {
        ErrorCode::EngineNotAuthorized => Some(CrewProblem::NeedsAuthorization),
        ErrorCode::EngineSignedOut | ErrorCode::EngineSignInEnded => Some(CrewProblem::SignedOut),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{ClaudeEngineState, ClaudeEngines, ClaudeSignInKind};
    use jiff::Timestamp;

    use super::*;

    fn seen(cli: ClaudeEngineStanding, desktop: ClaudeEngineStanding) -> InstanceStatus {
        let state = |state| ClaudeEngineState {
            state,
            email: None,
            authorized_as: None,
            organization: None,
            sign_in_kind: None,
        };
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        status.engines = Some(Box::new(ClaudeEngines {
            cli: state(cli),
            desktop: state(desktop),
            auto: match (cli, desktop) {
                (ClaudeEngineStanding::SignedOut, ClaudeEngineStanding::SignedOut) => None,
                (ClaudeEngineStanding::SignedOut, _) => Some(ClaudeEngine::Desktop),
                _ => Some(ClaudeEngine::Cli),
            },
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in: None,
            terminal_sign_in: None,
            api_key: None,
        }));
        status
    }

    #[test]
    fn the_second_sign_in_has_troubles_of_its_own() {
        let status = seen(
            ClaudeEngineStanding::Ready,
            ClaudeEngineStanding::NeedsAuthorization,
        );
        let auto = ClaudeEngineSetting::Auto;
        let own = standing(&status, auto, None);
        assert_eq!(
            (own.engine, own.is_second, own.problem),
            (ClaudeEngine::Cli, false, None)
        );
        let second = standing(&status, auto, Some(ClaudeEngine::Desktop));
        assert!(second.is_second);
        assert_eq!(second.problem, Some(CrewProblem::NeedsAuthorization));
        let set = standing(&status, ClaudeEngineSetting::Desktop, None);
        assert_eq!(set, second);
        let only_desktop = standing(
            &seen(ClaudeEngineStanding::SignedOut, ClaudeEngineStanding::Ready),
            auto,
            None,
        );
        assert_eq!(only_desktop.engine, ClaudeEngine::Desktop);
        assert_eq!(only_desktop.problem, None);
    }

    #[test]
    fn a_key_works_though_the_accounts_sign_in_was_just_read_as_ended() {
        let mut status = seen(ClaudeEngineStanding::Ready, ClaudeEngineStanding::SignedOut);
        status.sign_in_ended = true;
        let auto = ClaudeEngineSetting::Auto;
        assert_eq!(
            standing(&status, auto, None).problem,
            Some(CrewProblem::SignedOut)
        );
        status.engines.as_mut().unwrap().cli.sign_in_kind = Some(ClaudeSignInKind::Api);
        assert_eq!(standing(&status, auto, None).problem, None);
    }

    #[test]
    fn one_sign_in_is_the_accounts_own_and_unknown_is_tried() {
        let mut status = seen(ClaudeEngineStanding::Ready, ClaudeEngineStanding::Ready);
        status.engines.as_mut().unwrap().is_one_sign_in = true;
        let same = standing(
            &status,
            ClaudeEngineSetting::Auto,
            Some(ClaudeEngine::Desktop),
        );
        assert!(!same.is_second);
        let mut unread = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let tried = standing(&unread, ClaudeEngineSetting::Auto, None);
        assert_eq!((tried.engine, tried.problem), (ClaudeEngine::Cli, None));
        unread.sign_in_ended = true;
        assert_eq!(
            standing(&unread, ClaudeEngineSetting::Auto, None).problem,
            Some(CrewProblem::SignedOut)
        );
    }
}
