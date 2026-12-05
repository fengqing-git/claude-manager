//! Serious things that went wrong while 協作 runs, which phones hear of as plain alerts: the
//! daemon back after a crash, the git guard stepping in, this computer nearly out of files to
//! open, an account's Linux gone. Only the kind and an account's name ever leave the computer,
//! never a path or a command.

use std::collections::HashMap;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ErrorCode, Event, InstanceState, NoticeCode};
use tokio::time::Instant;

/// Each alert is told at most once this often.
const AGAIN_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Alert {
    /// The daemon is back after it stopped unexpectedly.
    Crashed,
    /// The git guard set aside, or could not undo, a change of a shared repository.
    GitGuard(Option<InstanceId>),
    FilesLow,
    /// An account's Linux stopped unexpectedly.
    LinuxStopped(InstanceId),
}

impl Alert {
    /// The alert an event of the daemon is, if any.
    pub(crate) fn of(event: &Event) -> Option<Self> {
        match event {
            Event::Notice(notice) => match notice.code {
                NoticeCode::GitConfigReverted
                | NoticeCode::GitHookQuarantined
                | NoticeCode::GitLinkQuarantined
                | NoticeCode::GitGuardFailed => Some(Self::GitGuard(notice.instance)),
                NoticeCode::OpenFilesLow => Some(Self::FilesLow),
                _ => None,
            },
            Event::InstanceStatus(change) => match &change.status.state {
                InstanceState::Failed { error } if error.code == ErrorCode::VmCrashed => {
                    Some(Self::LinuxStopped(change.instance))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The account it names.
    pub(crate) fn account(self) -> Option<InstanceId> {
        match self {
            Self::GitGuard(account) => account,
            Self::LinuxStopped(account) => Some(account),
            Self::Crashed | Self::FilesLow => None,
        }
    }

    /// What names it among notifications.
    pub(crate) fn key(self) -> String {
        let account = self
            .account()
            .map(|account| account.to_string())
            .unwrap_or_default();
        let kind = match self {
            Self::Crashed => "crashed",
            Self::GitGuard(_) => "git",
            Self::FilesLow => "files",
            Self::LinuxStopped(_) => "linux",
        };
        format!("{kind}:{account}")
    }
}

/// When each alert was last told.
#[derive(Debug, Default)]
pub(crate) struct Alerts(HashMap<Alert, Instant>);

impl Alerts {
    /// Whether `alert` is news now.
    pub(crate) fn is_news(&mut self, alert: Alert, now: Instant) -> bool {
        let is_recent = self
            .0
            .get(&alert)
            .is_some_and(|told| now.duration_since(*told) < AGAIN_AFTER);
        if !is_recent {
            self.0.insert(alert, now);
        }
        !is_recent
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::Notice;

    use super::*;

    #[test]
    fn guard_notices_and_low_files_are_alerts_and_others_are_not() {
        let alert = |code| Alert::of(&Event::Notice(Notice::new(code, None)));
        assert_eq!(
            alert(NoticeCode::GitHookQuarantined),
            Some(Alert::GitGuard(None))
        );
        assert_eq!(alert(NoticeCode::OpenFilesLow), Some(Alert::FilesLow));
        assert_eq!(alert(NoticeCode::IdleStopped), None);
    }

    #[test]
    fn each_alert_is_told_at_most_once_an_hour() {
        let (mut alerts, now) = (Alerts::default(), Instant::now());
        let account = InstanceId::from(uuid::Uuid::nil());
        assert!(alerts.is_news(Alert::LinuxStopped(account), now));
        assert!(!alerts.is_news(Alert::LinuxStopped(account), now + AGAIN_AFTER / 2));
        assert!(alerts.is_news(Alert::FilesLow, now));
        assert!(alerts.is_news(Alert::LinuxStopped(account), now + AGAIN_AFTER));
    }
}
