//! Claude Code's question when the conversation it resumes belongs to another account than the
//! one it runs as (`docs/cross-account.md`). Where both accounts are of one organization and the
//! person agreed for it, the runner chooses `Copy to … and continue`, then `Continue`, reading
//! the screen again before every key; Claude Code then goes on in a copy of the conversation
//! under a new id, which the runner resumes from then on. Anything else, and any screen or step
//! that is not exactly as expected, it leaves to the person, saying why in the desktop state.

use std::time::Duration;

use cm_chat_screen::account_dialog::{self, AccountDialog, ChooseScreen, ConfirmScreen};
use cm_proto::chat::desktop::{AccountDialogReason, DesktopAccountDialog};
use tokio::sync::oneshot;
use tokio::time::Instant;
use uuid::Uuid;

use super::Runner;
use super::config::LaunchStart;
use crate::chat::effects::typing::TrustKey;
use crate::cross_account::Standing;

/// How long the screen stays still before it is read.
const QUIET: Duration = Duration::from_millis(300);
/// How often the screen is read while the dialog is being answered.
const LOOK_EVERY: Duration = Duration::from_millis(150);
/// How long the daemon may take to tell whose the conversation is.
const ASK_WAIT: Duration = Duration::from_secs(10);
/// How long a key may take to show on the screen.
const KEY_WAIT: Duration = Duration::from_secs(3);
/// How long the second screen may take to take keys; Claude Code waits half a second.
const ARM_WAIT: Duration = Duration::from_secs(5);
/// When a screen that could not be read is read again, with nothing printed since.
const UNREADABLE_AGAIN: Duration = Duration::from_secs(1);

/// What the screen showed, when it could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The dialog, when it is exactly one the app knows.
    pub(crate) dialog: Option<AccountDialog>,
    /// Its title is on the screen, known or not.
    pub(crate) is_shown: bool,
}

impl Seen {
    pub(crate) fn of(tail: &str) -> Self {
        Self {
            dialog: account_dialog::account_dialog(tail),
            is_shown: account_dialog::is_shown(tail),
        }
    }

    fn is_gone(&self) -> bool {
        self.dialog.is_none() && !self.is_shown
    }
}

/// What the runner does after a look.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Wait,
    /// Ask the daemon what the app may do.
    Ask,
    Press(Vec<TrustKey>),
}

#[derive(Debug)]
enum Step {
    Watching,
    Asking {
        since: Instant,
        answer: Option<oneshot::Receiver<Standing>>,
    },
    /// Keys pressed at `at` toward `Copy to … and continue`.
    ToCopy {
        at: Instant,
        plan: Plan,
    },
    /// Enter pressed on the copy.
    Chose {
        at: Instant,
        plan: Plan,
    },
    /// Keys pressed toward `Continue`.
    ToContinue {
        at: Instant,
        plan: Plan,
    },
    /// Enter pressed on `Continue`.
    Confirmed {
        at: Instant,
    },
    /// Left to the person until the dialog goes away.
    Left,
    /// Nothing more to watch for in this run.
    Done,
}

#[derive(Debug, Clone)]
struct Plan {
    /// The account the copy goes to, as the dialog names it.
    account: String,
    organization: Uuid,
}

/// Watches a resumed conversation's terminal for the dialog, and answers it where agreed.
#[derive(Debug)]
pub(crate) struct AccountSwitch {
    step: Step,
    /// When the screen was last read.
    looked_at: Option<Instant>,
    /// It could not be read then.
    was_unreadable: bool,
    /// Whom the first screen named: the conversation's account and the one Claude Code runs as.
    names: (Option<String>, Option<String>),
    /// What the desktop state says while the person is to choose.
    shown: Option<DesktopAccountDialog>,
    /// The dialog appeared in this run: a new session id after it is the copy's.
    has_appeared: bool,
    /// The runner may answer where agreed; else it only says what happened.
    answers: bool,
}

impl AccountSwitch {
    /// Only a resumed conversation can be another account's.
    pub(crate) fn for_start(start: &LaunchStart, answers: bool) -> Option<Self> {
        matches!(start, LaunchStart::Resume { .. }).then(|| Self {
            step: Step::Watching,
            looked_at: None,
            was_unreadable: false,
            names: (None, None),
            shown: None,
            has_appeared: false,
            answers,
        })
    }

    pub(crate) fn shown(&self) -> Option<&DesktopAccountDialog> {
        self.shown.as_ref()
    }

    pub(crate) fn has_appeared(&self) -> bool {
        self.has_appeared
    }

    /// The conversation got going in its session: the question is behind it.
    pub(crate) fn settled(&mut self) {
        if matches!(self.step, Step::Watching) {
            self.step = Step::Done;
        }
    }

    pub(crate) fn due(&self, last_output: Option<Instant>) -> Option<Instant> {
        let quiet = last_output.map(|at| at + QUIET);
        match self.step {
            Step::Done => None,
            Step::Watching | Step::Left => {
                let printed = last_output?;
                let is_new = self.looked_at.is_none_or(|looked| printed > looked);
                match self.looked_at {
                    Some(looked) if !is_new && self.was_unreadable => {
                        Some(looked + UNREADABLE_AGAIN)
                    }
                    _ => is_new.then(|| printed + QUIET),
                }
            }
            _ => {
                let next = self
                    .looked_at
                    .map_or_else(Instant::now, |at| at + LOOK_EVERY);
                Some(quiet.map_or(next, |quiet| next.max(quiet)))
            }
        }
    }

    /// The daemon was asked; its answer comes on `answer`.
    pub(crate) fn asked(&mut self, answer: oneshot::Receiver<Standing>) {
        if let Step::Asking { answer: slot, .. } = &mut self.step {
            *slot = Some(answer);
        }
    }

    /// Reads what the screen shows (`None`: it cannot be trusted now) and says what to do;
    /// `agreed` tells whether the person agrees for an organization now.
    pub(crate) fn next(
        &mut self,
        seen: Option<Seen>,
        last_output: Option<Instant>,
        now: Instant,
        agreed: impl Fn(Uuid) -> bool,
    ) -> Action {
        let is_quiet = last_output.is_none_or(|at| now.saturating_duration_since(at) >= QUIET);
        if matches!(self.step, Step::Done) || !is_quiet {
            return Action::Wait;
        }
        self.looked_at = Some(now);
        self.was_unreadable = seen.is_none();
        if let Some(Seen {
            dialog: Some(AccountDialog::Choose(choose)),
            ..
        }) = &seen
        {
            self.names = (choose.started_as.clone(), choose.signed_in_as.clone());
        }
        let step = std::mem::replace(&mut self.step, Step::Done);
        let (step, action) = self.step_on(step, seen, now, &agreed);
        self.step = step;
        action
    }

    fn step_on(
        &mut self,
        step: Step,
        seen: Option<Seen>,
        now: Instant,
        agreed: &dyn Fn(Uuid) -> bool,
    ) -> (Step, Action) {
        let Some(seen) = seen else {
            return self.waited(step, now);
        };
        match step {
            Step::Watching => match seen.dialog {
                Some(AccountDialog::Choose(_)) if self.answers => {
                    self.has_appeared = true;
                    let step = Step::Asking {
                        since: now,
                        answer: None,
                    };
                    (step, Action::Ask)
                }
                _ if seen.is_shown || seen.dialog.is_some() => {
                    self.has_appeared = true;
                    self.leave(AccountDialogReason::Unknown, None)
                }
                _ => (Step::Watching, Action::Wait),
            },
            Step::Asking { since, answer } => {
                if seen.is_gone() {
                    self.shown = None;
                    return (Step::Watching, Action::Wait);
                }
                let Some(AccountDialog::Choose(choose)) = seen.dialog else {
                    return self.leave(AccountDialogReason::Stopped, None);
                };
                let mut answer = answer;
                let standing = match answer.as_mut().map(oneshot::Receiver::try_recv) {
                    Some(Ok(standing)) => standing,
                    Some(Err(oneshot::error::TryRecvError::Closed)) => Standing::Unknown,
                    Some(Err(oneshot::error::TryRecvError::Empty)) | None => {
                        if now.saturating_duration_since(since) >= ASK_WAIT {
                            return self.leave(AccountDialogReason::Unknown, None);
                        }
                        return (Step::Asking { since, answer }, Action::Wait);
                    }
                };
                match standing {
                    Standing::Agreed { organization } if agreed(organization) => {
                        self.copy(&choose, organization, now, agreed)
                    }
                    Standing::Agreed { organization } | Standing::NotAgreed { organization } => {
                        self.leave(AccountDialogReason::NotAgreed, Some(organization))
                    }
                    Standing::OtherOrganization => {
                        self.leave(AccountDialogReason::OtherOrganization, None)
                    }
                    Standing::Unknown => self.leave(AccountDialogReason::Unknown, None),
                }
            }
            Step::ToCopy { at, plan } => match seen.dialog {
                Some(AccountDialog::Choose(choose))
                    if choose.is_recorded && is_same_copy(&choose, &plan) =>
                {
                    match choose.moves_to_copy() {
                        Some(moves) if moves.is_empty() => {
                            if !agreed(plan.organization) {
                                return self.leave(
                                    AccountDialogReason::NotAgreed,
                                    Some(plan.organization),
                                );
                            }
                            (
                                Step::Chose { at: now, plan },
                                Action::Press(vec![TrustKey::Enter]),
                            )
                        }
                        Some(_) if now.saturating_duration_since(at) < KEY_WAIT => {
                            (Step::ToCopy { at, plan }, Action::Wait)
                        }
                        _ => self.leave(AccountDialogReason::Stopped, None),
                    }
                }
                _ => self.leave(AccountDialogReason::Stopped, None),
            },
            Step::Chose { at, plan } => match seen.dialog {
                Some(AccountDialog::Confirm(confirm))
                    if confirm.is_recorded && is_same_target(&confirm, &plan) =>
                {
                    self.toward_continue(confirm, at, plan, now, agreed)
                }
                Some(AccountDialog::Choose(_)) if now.saturating_duration_since(at) < KEY_WAIT => {
                    (Step::Chose { at, plan }, Action::Wait)
                }
                _ => self.leave(AccountDialogReason::Stopped, None),
            },
            Step::ToContinue { at, plan } => match seen.dialog {
                Some(AccountDialog::Confirm(confirm))
                    if confirm.is_recorded && is_same_target(&confirm, &plan) =>
                {
                    if confirm.is_on_continue() {
                        if !agreed(plan.organization) {
                            return self
                                .leave(AccountDialogReason::NotAgreed, Some(plan.organization));
                        }
                        return (
                            Step::Confirmed { at: now },
                            Action::Press(vec![TrustKey::Enter]),
                        );
                    }
                    if now.saturating_duration_since(at) < KEY_WAIT {
                        return (Step::ToContinue { at, plan }, Action::Wait);
                    }
                    self.leave(AccountDialogReason::Stopped, None)
                }
                _ => self.leave(AccountDialogReason::Stopped, None),
            },
            Step::Confirmed { at } => {
                if seen.is_gone() {
                    self.shown = None;
                    return (Step::Done, Action::Wait);
                }
                match seen.dialog {
                    Some(AccountDialog::Confirm(_))
                        if now.saturating_duration_since(at) < KEY_WAIT =>
                    {
                        (Step::Confirmed { at }, Action::Wait)
                    }
                    _ => self.leave(AccountDialogReason::Stopped, None),
                }
            }
            Step::Left => {
                if seen.is_gone() {
                    self.shown = None;
                    return (Step::Watching, Action::Wait);
                }
                (Step::Left, Action::Wait)
            }
            Step::Done => (Step::Done, Action::Wait),
        }
    }

    /// A look that could not read the screen: steps that wait for a key give up in time.
    fn waited(&mut self, step: Step, now: Instant) -> (Step, Action) {
        let deadline = match &step {
            Step::Asking { since, .. } => Some(*since + ASK_WAIT),
            Step::ToCopy { at, .. } | Step::ToContinue { at, .. } | Step::Confirmed { at } => {
                Some(*at + KEY_WAIT)
            }
            Step::Chose { at, .. } => Some(*at + ARM_WAIT),
            Step::Watching | Step::Left | Step::Done => None,
        };
        match deadline {
            Some(deadline) if now >= deadline => self.leave(AccountDialogReason::Stopped, None),
            _ => (step, Action::Wait),
        }
    }

    fn copy(
        &mut self,
        choose: &ChooseScreen,
        organization: Uuid,
        now: Instant,
        agreed: &dyn Fn(Uuid) -> bool,
    ) -> (Step, Action) {
        if !choose.is_recorded {
            // Only screens seen on a real Claude Code are answered.
            return self.leave(AccountDialogReason::Stopped, None);
        }
        let (Some(account), Some(moves)) = (choose.copy_account(), choose.moves_to_copy()) else {
            return self.leave(AccountDialogReason::Unknown, None);
        };
        let plan = Plan {
            account: account.to_owned(),
            organization,
        };
        if !agreed(organization) {
            return self.leave(AccountDialogReason::NotAgreed, Some(organization));
        }
        if moves.is_empty() {
            return (
                Step::Chose { at: now, plan },
                Action::Press(vec![TrustKey::Enter]),
            );
        }
        (Step::ToCopy { at: now, plan }, Action::Press(keys(&moves)))
    }

    fn toward_continue(
        &mut self,
        confirm: ConfirmScreen,
        at: Instant,
        plan: Plan,
        now: Instant,
        agreed: &dyn Fn(Uuid) -> bool,
    ) -> (Step, Action) {
        let Some(moves) = confirm.moves_to_continue() else {
            // It takes no keys yet.
            if now.saturating_duration_since(at) < ARM_WAIT {
                return (Step::Chose { at, plan }, Action::Wait);
            }
            return self.leave(AccountDialogReason::Stopped, None);
        };
        if !agreed(plan.organization) {
            return self.leave(AccountDialogReason::NotAgreed, Some(plan.organization));
        }
        if moves.is_empty() {
            return (
                Step::Confirmed { at: now },
                Action::Press(vec![TrustKey::Enter]),
            );
        }
        (
            Step::ToContinue { at: now, plan },
            Action::Press(keys(&moves)),
        )
    }

    fn leave(&mut self, reason: AccountDialogReason, organization: Option<Uuid>) -> (Step, Action) {
        let (started_as, signed_in_as) = self.names.clone();
        self.shown = Some(DesktopAccountDialog {
            started_as,
            signed_in_as,
            reason,
            organization: organization.filter(|_| reason == AccountDialogReason::NotAgreed),
        });
        (Step::Left, Action::Wait)
    }
}

fn keys(moves: &[&'static [u8]]) -> Vec<TrustKey> {
    moves
        .iter()
        .map(|key| {
            if *key == cm_chat_screen::input::ARROW_UP {
                TrustKey::Up
            } else {
                TrustKey::Down
            }
        })
        .collect()
}

/// The text without whitespace, as the terminal may have wrapped it.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_same_copy(choose: &ChooseScreen, plan: &Plan) -> bool {
    choose
        .copy_account()
        .is_some_and(|account| squeezed(account) == squeezed(&plan.account))
}

fn is_same_target(confirm: &ConfirmScreen, plan: &Plan) -> bool {
    squeezed(&confirm.account) == squeezed(&plan.account)
}

impl Runner {
    pub(crate) fn account_switch_due(&self) -> Option<Instant> {
        let last_output = self.screen.last_output().map(Instant::from_std);
        self.account_switch.as_ref()?.due(last_output)
    }

    /// Looks at a resumed conversation's screen for Claude Code's question about another
    /// account, and answers it where the person agreed.
    pub(crate) fn look_at_account_switch(&mut self) {
        let Some(switch) = self.account_switch.as_mut() else {
            return;
        };
        let now = Instant::now();
        let seen = self
            .screen
            .read_tail(account_dialog::TAIL_ROWS, account_dialog::is_fresh_enough)
            .map(|tail| Seen::of(&tail));
        let last_output = self.screen.last_output().map(Instant::from_std);
        let before = switch.shown.clone();
        let opener = &self.opener;
        let action = switch.next(seen, last_output, now, |organization| {
            opener.has_agreed(organization)
        });
        match action {
            Action::Wait => {}
            Action::Ask => {
                let session = self.config.start.session().to_owned();
                let answer = opener.account_standing(&self.host, &session, self.engine.used);
                switch.asked(answer);
            }
            Action::Press(keys) => {
                let terminal = self.terminal.as_ref().filter(|link| !link.is_over);
                for key in keys {
                    crate::chat::effects::typing::press(terminal, key);
                }
            }
        }
        if switch.shown != before {
            if let Some(shown) = &switch.shown {
                tracing::info!(host = %self.host.id, reason = ?shown.reason, "Claude Code's question about another account is left to the person");
            }
            self.desktop_shown = None;
            self.after_input();
        }
    }

    /// The plugin named the session `claude` runs in: after the question, a new one is the copy,
    /// which is resumed from then on.
    pub(crate) fn account_switch_session(&mut self, session: &str) {
        let Some(switch) = &self.account_switch else {
            return;
        };
        if switch.has_appeared()
            && cm_proto::chat::is_session_id(session)
            && session != self.config.start.session()
        {
            self.own_session = Some(session.to_owned());
            tracing::info!(host = %self.host.id, "the conversation goes on in its copy for this account");
        }
    }
}

#[cfg(test)]
mod tests;
