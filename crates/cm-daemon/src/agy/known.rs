//! What is known of one account's agy: how far its installation is, as its Linux says, what it
//! showed last, and a sign-in under way.

use std::sync::Arc;

use cm_chat_proto::limits::cut_chars;
use cm_instance::{AgyError, AgyInstall};
use cm_proto::{
    ApiError, ErrorCode, ProviderChatLimit, ProviderProblem, ProviderQuota, ProviderSetup,
    ProviderSignIn, ProviderSignInStep, ProviderSigningIn, ProviderStatus,
};
use jiff::Timestamp;

use super::AGY;
use super::seen::{KeptModels, Seen};
use super::switched_off::is_page;
use crate::runtime::real::mapping;

/// How many of its conversations run at once where nobody chose. Nobody knows that more would
/// get anybody switched off; each takes some 180 MB.
const USUAL_CHATS: u32 = 2;
/// Of what the provider says of a problem.
const MAX_PROBLEM_WORDS: usize = 2_000;
/// How agy says that it has nothing to go by, or that whoever it asked wants somebody to sign in.
const NOBODY: &str = "Authentication required";

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Known {
    setup: ProviderSetup,
    pub(super) seen: Seen,
    /// Where somebody chose.
    pub(super) chat_limit: Option<u32>,
    pub(super) signing_in: Option<ProviderSigningIn>,
    /// How often what it is signed in with changed since the daemon started: a program that began
    /// before goes by what was then.
    pub(super) sign_ins: u64,
    /// The models are those of whoever was there before, for as long as nobody read them again.
    pub(super) are_models_old: bool,
}

impl Default for Known {
    fn default() -> Self {
        Self::as_seen(Seen::default(), None)
    }
}

impl Known {
    /// Before its Linux says anything.
    pub(super) fn as_seen(seen: Seen, chat_limit: Option<u32>) -> Self {
        Self {
            setup: ProviderSetup::Waiting,
            seen,
            chat_limit,
            signing_in: None,
            sign_ins: 0,
            are_models_old: false,
        }
    }

    pub(super) fn status(&self) -> ProviderStatus {
        let setup = match &self.setup {
            // Nothing looks at it while Linux is off: what was there still is.
            ProviderSetup::Waiting if self.seen.version.is_some() => ProviderSetup::Ready,
            setup => setup.clone(),
        };
        ProviderStatus {
            provider: AGY,
            setup,
            version: self.seen.version.clone(),
            sign_in: self.seen.sign_in.clone(),
            signing_in: self.signing_in.clone(),
            problem: self.seen.problem.clone(),
            chat_limit: Some(ProviderChatLimit {
                limit: self.chat_limit.unwrap_or(USUAL_CHATS),
                usual: USUAL_CHATS,
            }),
        }
    }

    /// `command`: the account's.
    pub(super) fn take_install(&mut self, install: &AgyInstall, command: &str) {
        self.setup = match install {
            AgyInstall::Waiting => ProviderSetup::Waiting,
            AgyInstall::Installing { percent } => ProviderSetup::Installing { percent: *percent },
            AgyInstall::Ready { .. } => ProviderSetup::Ready,
            AgyInstall::Failed { detail } => ProviderSetup::Failed {
                error: mapping::agy_error(&AgyError::NotInstalled(detail.clone()), command),
            },
        };
        if let AgyInstall::Ready { version } = install {
            self.seen.version = Some(version.clone());
        }
    }

    pub(super) fn has_failed_to_install(&self) -> bool {
        matches!(self.setup, ProviderSetup::Failed { .. })
    }

    /// Whether nothing may be asked of Google for whoever is signed in.
    pub(super) fn is_suspended(&self) -> bool {
        matches!(self.seen.problem, Some(ProviderProblem::Suspended { .. }))
    }

    /// Whether it goes by a key for another service than Google.
    pub(super) fn goes_elsewhere(&self) -> bool {
        matches!(&self.seen.sign_in, ProviderSignIn::ApiKey { host: Some(_) })
    }

    /// Somebody signed in here just now, or handed in a key: whatever was wrong was wrong with
    /// what there was before. A sign-in that began since goes on ([`Self::ended`]).
    pub(super) fn signed_in(&mut self, now: ProviderSignIn) {
        self.changed_hands(now);
        self.sign_ins += 1;
    }

    /// The person signed out: neither a key nor an account is left.
    pub(super) fn signed_out(&mut self) {
        self.signed_in(ProviderSignIn::SignedOut);
    }

    fn changed_hands(&mut self, now: ProviderSignIn) {
        self.seen.sign_in = now;
        self.seen.quota = None;
        // Its settings are what they are, whoever is signed in.
        self.seen
            .problem
            .take_if(|problem| !matches!(problem, ProviderProblem::SettingsBroken { .. }));
        self.are_models_old = true;
    }

    /// The sign-in that began at `started_at` is over, and nothing shows of it.
    pub(super) fn ended(&mut self, started_at: Timestamp) {
        self.signing_in
            .take_if(|signing_in| signing_in.started_at == started_at);
    }

    /// What a look found: somebody may have signed in or out in a terminal.
    pub(super) fn take_sign_in(&mut self, now: ProviderSignIn) {
        let before = &self.seen.sign_in;
        let is_told = matches!(
            before,
            ProviderSignIn::LeftBehind | ProviderSignIn::Ended { .. }
        );
        if *before == now || (now == ProviderSignIn::SignedOut && is_told) {
            // Linux cannot tell why nobody is there.
            return;
        }
        let is_first = *before == ProviderSignIn::Unread;
        let was_account = matches!(before, ProviderSignIn::Account { .. });
        let is_same = is_same_person(before, &now);
        let is_anybody = matches!(
            now,
            ProviderSignIn::ApiKey { .. } | ProviderSignIn::Account { .. }
        );
        if is_anybody && !is_first && !(is_same && was_account) {
            self.sign_ins += 1;
        }
        // Somebody signed in after all: that it failed before is over. One under way says itself
        // how it ends.
        self.signing_in.take_if(|one| is_anybody && has_failed(one));
        if is_same || is_first {
            self.seen.sign_in = with_name_of(before, now);
        } else {
            self.changed_hands(now);
        }
    }

    /// It is not taken any more: somebody has to sign in again, or bring another key.
    pub(super) fn sign_in_ended(&mut self) {
        match &self.seen.sign_in {
            ProviderSignIn::Account { email, .. } => {
                let email = email.clone();
                self.seen.sign_in = ProviderSignIn::Ended { email };
            }
            ProviderSignIn::ApiKey { .. } => self.take_problem(ProviderProblem::KeyRefused {
                words: NOBODY.into(),
                at: Timestamp::now(),
            }),
            ProviderSignIn::Unread
            | ProviderSignIn::SignedOut
            | ProviderSignIn::LeftBehind
            | ProviderSignIn::Ended { .. }
            | ProviderSignIn::Unknown => {}
        }
    }

    /// Nothing is worse than to be switched off, and that is for the person to say over.
    pub(super) fn take_problem(&mut self, problem: ProviderProblem) {
        let problem = match problem {
            // Only Google can switch a Google account off. What another service says with the same
            // words is a refusal like any other.
            ProviderProblem::Suspended { words, at, .. } if self.goes_elsewhere() => {
                ProviderProblem::KeyRefused {
                    words: cut(&words),
                    at,
                }
            }
            ProviderProblem::Suspended {
                words,
                appeal_page,
                at,
            } => ProviderProblem::Suspended {
                words: cut(&words),
                appeal_page: appeal_page.filter(|page| is_page(page)),
                at,
            },
            _ if self.is_suspended() => return,
            ProviderProblem::KeyRefused { words, at } => match self.seen.sign_in {
                ProviderSignIn::ApiKey { .. } | ProviderSignIn::Unread => {
                    ProviderProblem::KeyRefused {
                        words: cut(&words),
                        at,
                    }
                }
                // Of one that is gone.
                _ => return,
            },
            ProviderProblem::SettingsBroken { file, words } => ProviderProblem::SettingsBroken {
                file,
                words: words.map(|words| cut(&words)),
            },
            ProviderProblem::Unknown => return,
        };
        self.seen.problem = Some(problem);
    }

    /// A turn went through.
    pub(super) fn worked(&mut self) {
        if !self.is_suspended() {
            self.seen.problem = None;
        }
    }

    /// Whether agy reads its settings, as somebody just found. Any other error says nothing of it.
    pub(super) fn take_settings(&mut self, result: &Result<(), ApiError>) {
        match result {
            Ok(()) => {
                self.seen
                    .problem
                    .take_if(|problem| matches!(problem, ProviderProblem::SettingsBroken { .. }));
            }
            Err(error) if error.code == ErrorCode::ProviderSettingsBroken => {
                let param = |key| error.param(key).map(str::to_owned);
                self.take_problem(ProviderProblem::SettingsBroken {
                    file: param("file").unwrap_or_default(),
                    words: param("detail"),
                });
            }
            Err(_) => {}
        }
    }

    pub(super) fn take_models(&mut self, now: KeptModels) {
        let before = self.seen.models.as_deref();
        let default_model = now.default_model.or_else(|| {
            // Not every way to ask for them tells it.
            let before = before?.default_model.clone()?;
            now.models
                .iter()
                .any(|model| model.id == before)
                .then_some(before)
        });
        self.seen.models = Some(Arc::new(KeptModels {
            default_model,
            ..now
        }));
        self.are_models_old = false;
    }

    /// Read when `sign_ins` was what is given: it may be of whoever was there before.
    pub(super) fn take_quota(&mut self, quota: ProviderQuota, sign_ins: u64) {
        let has_any = matches!(self.seen.sign_in, ProviderSignIn::Account { .. });
        if self.sign_ins == sign_ins && has_any {
            self.seen.quota = Some(quota);
        }
    }
}

/// As far as the program names them.
fn is_same_person(before: &ProviderSignIn, now: &ProviderSignIn) -> bool {
    let email = |sign_in: &ProviderSignIn| match sign_in {
        ProviderSignIn::Account { email, .. } | ProviderSignIn::Ended { email } => {
            Some(email.clone())
        }
        _ => None,
    };
    match (email(before), email(now)) {
        (Some(Some(before)), Some(Some(now))) => before == now,
        (Some(_), Some(_)) => true,
        _ => false,
    }
}

/// The program does not always name them, tells their plan only as they sign in, and it is the
/// same person.
fn with_name_of(before: &ProviderSignIn, now: ProviderSignIn) -> ProviderSignIn {
    let (known, known_plan) = match before {
        ProviderSignIn::Account { email, plan } => (email.clone(), plan.clone()),
        ProviderSignIn::Ended { email } => (email.clone(), None),
        _ => (None, None),
    };
    match now {
        ProviderSignIn::Account { email, plan } => ProviderSignIn::Account {
            email: email.or(known),
            plan: plan.or(known_plan),
        },
        ProviderSignIn::Ended { email } => ProviderSignIn::Ended {
            email: email.or(known),
        },
        now => now,
    }
}

fn has_failed(signing_in: &ProviderSigningIn) -> bool {
    matches!(signing_in.step, ProviderSignInStep::Failed { .. })
}

fn cut(words: &str) -> String {
    cut_chars(words, MAX_PROBLEM_WORDS).to_owned()
}

#[cfg(test)]
#[path = "known_tests.rs"]
mod tests;
