//! A phone's switches: what it may do besides looking. They are kept with the phone's keys in
//! the keychain item, which decides; the database row only mirrors them for the settings, so
//! changing `state.db` gives no phone more than it had.
//!
//! Each switch builds on the one before it: answering on sending, full access on answering
//! (the modes full access opens need the switch to answer too, `cm_remote`'s `needs.rs`), the
//! terminal on full access (in it a phone can do all full access lets it and more: switch to
//! bypassing permissions, run `!` commands), and starting and stopping accounts on sending,
//! beside answering. A phone that may only look has nothing else on: one whose ground is off
//! counts as off.

use cm_proto::{ApiError, UpdatePairedPhone};
use cm_remote::api::{PhoneCapabilities, PhoneCapability};

/// 「可以送訊息」「可以回答」「可以使用完整訪問權限」「啟動與停止帳號」「終端機」. Looking needs
/// no switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Switches {
    pub(crate) can_send: bool,
    pub(crate) can_answer: bool,
    pub(crate) can_full_access: bool,
    pub(crate) can_start_stop: bool,
    pub(crate) can_terminal: bool,
}

impl Switches {
    /// What a newly paired phone may do.
    pub(crate) const NEW_PHONE: Self = Self {
        can_send: true,
        can_answer: true,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
    };
    /// Looking only: what holds when nothing trustworthy says more.
    pub(crate) const VIEW_ONLY: Self = Self {
        can_send: false,
        can_answer: false,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
    };
    /// A pairing written before the switches were kept with its keys: sending, which every phone
    /// could then, and nothing the database alone claimed.
    pub(crate) const BEFORE_KEPT: Self = Self {
        can_send: true,
        can_answer: false,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
    };

    pub(crate) fn capabilities(self) -> PhoneCapabilities {
        let mut capabilities = PhoneCapabilities::of(&[PhoneCapability::View]);
        for (is_on, capability) in [
            (self.can_send, PhoneCapability::Send),
            (self.can_answer, PhoneCapability::Answer),
            (self.can_full_access, PhoneCapability::FullAccess),
            (self.can_start_stop, PhoneCapability::StartStop),
            (self.can_terminal, PhoneCapability::ChatTerminal),
        ] {
            if is_on {
                capabilities = capabilities.with(capability);
            }
        }
        capabilities
    }

    /// Off wherever the switch it builds on is off.
    pub(crate) fn grounded(self) -> Self {
        let can_answer = self.can_answer && self.can_send;
        let can_full_access = self.can_full_access && can_answer;
        Self {
            can_send: self.can_send,
            can_answer,
            can_full_access,
            can_start_stop: self.can_start_stop && self.can_send,
            can_terminal: self.can_terminal && can_full_access,
        }
    }

    /// What `change` makes of these switches. Turning one off turns off the ones that build on
    /// it; turning one on needs the ones it builds on on, as the change leaves them.
    pub(crate) fn changed(self, change: SwitchChange) -> Result<Self, MissingSwitch> {
        let after = Self {
            can_send: change.send.unwrap_or(self.can_send),
            can_answer: change.answer.unwrap_or(self.can_answer),
            can_full_access: change.full_access.unwrap_or(self.can_full_access),
            can_start_stop: change.start_stop.unwrap_or(self.can_start_stop),
            can_terminal: change.terminal.unwrap_or(self.can_terminal),
        };
        let needs_send = change.answer == Some(true)
            || change.full_access == Some(true)
            || change.start_stop == Some(true)
            || change.terminal == Some(true);
        if needs_send && !after.can_send {
            return Err(MissingSwitch::Send);
        }
        let needs_answer = change.full_access == Some(true) || change.terminal == Some(true);
        if needs_answer && !after.can_answer {
            return Err(MissingSwitch::Answer);
        }
        if change.terminal == Some(true) && !after.can_full_access {
            return Err(MissingSwitch::FullAccess);
        }
        Ok(after.grounded())
    }

    /// The switches `self` turns on that `before` had off.
    pub(crate) fn raised_from(self, before: Self) -> Raised {
        Raised {
            send: self.can_send && !before.can_send,
            answer: self.can_answer && !before.can_answer,
            full_access: self.can_full_access && !before.can_full_access,
            start_stop: self.can_start_stop && !before.can_start_stop,
            terminal: self.can_terminal && !before.can_terminal,
        }
    }

    /// The database's copy as the keychain has to allow it: a switch is on only when both say
    /// so. Returns that and whether the copy claimed a switch the keychain does not, which only
    /// a change made around the daemon does.
    pub(crate) fn with_copy(self, copy: SwitchCopy) -> (Self, bool) {
        let is_tampered = (copy.can_answer && !self.can_answer)
            || (copy.can_full_access && !self.can_full_access)
            || (copy.can_start_stop && !self.can_start_stop)
            || (copy.can_terminal && !self.can_terminal);
        let lowest = Self {
            can_send: self.can_send,
            can_answer: self.can_answer && copy.can_answer,
            can_full_access: self.can_full_access && copy.can_full_access,
            can_start_stop: self.can_start_stop && copy.can_start_stop,
            can_terminal: self.can_terminal && copy.can_terminal,
        };
        (lowest.grounded(), is_tampered)
    }

    /// What the database's copy holds of these.
    pub(crate) fn copy(self) -> SwitchCopy {
        SwitchCopy {
            can_answer: self.can_answer,
            can_full_access: self.can_full_access,
            can_start_stop: self.can_start_stop,
            can_terminal: self.can_terminal,
        }
    }
}

/// The switches the database's row mirrors; sending is not among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SwitchCopy {
    pub(crate) can_answer: bool,
    pub(crate) can_full_access: bool,
    pub(crate) can_start_stop: bool,
    pub(crate) can_terminal: bool,
}

impl SwitchCopy {
    pub(crate) fn of(row: &cm_store::RemotePhoneRecord) -> Self {
        Self {
            can_answer: row.can_answer,
            can_full_access: row.can_full_access,
            can_start_stop: row.can_start_stop,
            can_terminal: row.can_terminal,
        }
    }

    pub(crate) fn write(self, row: &mut cm_store::RemotePhoneRecord) {
        row.can_answer = self.can_answer;
        row.can_full_access = self.can_full_access;
        row.can_start_stop = self.can_start_stop;
        row.can_terminal = self.can_terminal;
    }
}

/// What one `remote.phoneSet` asks of the switches: each `None` stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SwitchChange {
    pub(crate) send: Option<bool>,
    pub(crate) answer: Option<bool>,
    pub(crate) full_access: Option<bool>,
    pub(crate) start_stop: Option<bool>,
    pub(crate) terminal: Option<bool>,
}

impl SwitchChange {
    pub(crate) fn of(update: &UpdatePairedPhone) -> Self {
        Self {
            send: update.can_send,
            answer: update.can_answer,
            full_access: update.can_use_full_access,
            start_stop: update.can_start_stop,
            terminal: update.can_use_terminal,
        }
    }

    /// Turning on what `raised` says, nothing else.
    #[cfg(test)]
    pub(crate) fn raising(raised: Raised) -> Self {
        let on = |is_on: bool| is_on.then_some(true);
        Self {
            send: on(raised.send),
            answer: on(raised.answer),
            full_access: on(raised.full_access),
            start_stop: on(raised.start_stop),
            terminal: on(raised.terminal),
        }
    }

    /// The switches it asks to turn on, whether or not they are on already.
    pub(crate) fn asked_on(self) -> Raised {
        Raised {
            send: self.send == Some(true),
            answer: self.answer == Some(true),
            full_access: self.full_access == Some(true),
            start_stop: self.start_stop == Some(true),
            terminal: self.terminal == Some(true),
        }
    }
}

/// The switch a change would turn one on over, while it stays off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MissingSwitch {
    Send,
    Answer,
    FullAccess,
}

impl MissingSwitch {
    pub(crate) fn to_api(self) -> ApiError {
        let needs = match self {
            Self::Send => "canSend",
            Self::Answer => "canAnswer",
            Self::FullAccess => "canUseFullAccess",
        };
        ApiError::invalid_request("a switch can only be on over the one it builds on")
            .with_param("needs", needs)
    }
}

/// The switches one change turns on, which the system's verification has to cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Raised {
    pub(crate) send: bool,
    pub(crate) answer: bool,
    pub(crate) full_access: bool,
    pub(crate) start_stop: bool,
    pub(crate) terminal: bool,
}

impl Raised {
    pub(crate) const FULL_ACCESS: Self = Self {
        send: false,
        answer: false,
        full_access: true,
        start_stop: false,
        terminal: false,
    };

    pub(crate) fn is_any(self) -> bool {
        self.send || self.answer || self.full_access || self.start_stop || self.terminal
    }

    /// Whether every switch `self` turns on is one `bound` was verified for.
    pub(crate) fn is_within(self, bound: Self) -> bool {
        (!self.send || bound.send)
            && (!self.answer || bound.answer)
            && (!self.full_access || bound.full_access)
            && (!self.start_stop || bound.start_stop)
            && (!self.terminal || bound.terminal)
    }
}

#[cfg(test)]
#[path = "switches_start_stop_tests.rs"]
mod start_stop_tests;

#[cfg(test)]
#[path = "switches_terminal_tests.rs"]
mod terminal_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn copied(can_answer: bool, can_full_access: bool) -> SwitchCopy {
        SwitchCopy {
            can_answer,
            can_full_access,
            can_start_stop: false,
            can_terminal: false,
        }
    }

    #[test]
    fn each_switch_gives_its_capability_and_looking_needs_none() {
        let view_only = Switches::VIEW_ONLY.capabilities();
        assert!(view_only.contains(PhoneCapability::View));
        assert!(!view_only.contains(PhoneCapability::Send));
        let new_phone = Switches::NEW_PHONE.capabilities();
        assert!(new_phone.contains(PhoneCapability::Send));
        assert!(new_phone.contains(PhoneCapability::Answer));
        assert!(!new_phone.contains(PhoneCapability::FullAccess));
        let answer_only = Switches {
            can_answer: true,
            ..Switches::VIEW_ONLY
        };
        assert!(!answer_only.capabilities().contains(PhoneCapability::Send));
    }

    #[test]
    fn tells_which_switches_go_on() {
        let raised = Switches::NEW_PHONE.raised_from(Switches::VIEW_ONLY);
        assert_eq!(
            raised,
            Raised {
                send: true,
                answer: true,
                full_access: false,
                start_stop: false,
                terminal: false,
            }
        );
        assert!(
            !Switches::VIEW_ONLY
                .raised_from(Switches::NEW_PHONE)
                .is_any()
        );
        assert!(Raised::FULL_ACCESS.is_within(Raised::FULL_ACCESS));
        assert!(!raised.is_within(Raised::FULL_ACCESS));
        assert!(Raised::default().is_within(Raised::default()));
    }

    #[test]
    fn a_copy_that_claims_more_is_caught_and_never_wins() {
        let kept = Switches::NEW_PHONE;
        assert_eq!(kept.with_copy(copied(true, false)), (kept, false));
        // Someone wrote full access into the database.
        assert_eq!(kept.with_copy(copied(true, true)), (kept, true));
        // A copy that says less lowers what holds, without counting as tampering.
        let lower = kept.with_copy(copied(false, false));
        assert_eq!(
            lower,
            (
                Switches {
                    can_answer: false,
                    ..kept
                },
                false
            )
        );
        let no_answer = Switches {
            can_answer: false,
            ..kept
        };
        assert!(no_answer.with_copy(copied(true, false)).1);
        // Kept from before the switches built on each other: answering without sending.
        let ungrounded = Switches {
            can_send: false,
            ..kept
        };
        assert_eq!(
            ungrounded.with_copy(copied(true, false)),
            (Switches::VIEW_ONLY, false)
        );
    }

    #[test]
    fn each_switch_counts_only_over_the_one_it_builds_on() {
        let all = Switches {
            can_full_access: true,
            ..Switches::NEW_PHONE
        };
        let answering_blind = Switches {
            can_send: false,
            ..all
        };
        assert_eq!(answering_blind.grounded(), Switches::VIEW_ONLY);
        let full_without_answer = Switches {
            can_answer: false,
            ..all
        };
        assert_eq!(full_without_answer.grounded(), Switches::BEFORE_KEPT);
        assert_eq!(all.grounded(), all);
    }

    #[test]
    fn turning_one_off_turns_off_what_builds_on_it() {
        let all = Switches {
            can_full_access: true,
            ..Switches::NEW_PHONE
        };
        let send_off = SwitchChange {
            send: Some(false),
            ..SwitchChange::default()
        };
        assert_eq!(all.changed(send_off), Ok(Switches::VIEW_ONLY));
        let answer_off = SwitchChange {
            answer: Some(false),
            ..SwitchChange::default()
        };
        assert_eq!(all.changed(answer_off), Ok(Switches::BEFORE_KEPT));
        let full_off = SwitchChange {
            full_access: Some(false),
            ..SwitchChange::default()
        };
        assert_eq!(all.changed(full_off), Ok(Switches::NEW_PHONE));
    }

    #[test]
    fn turning_one_on_needs_what_it_builds_on() {
        let full_on = SwitchChange {
            full_access: Some(true),
            ..SwitchChange::default()
        };
        assert_eq!(
            Switches::BEFORE_KEPT.changed(full_on),
            Err(MissingSwitch::Answer)
        );
        assert_eq!(
            Switches::VIEW_ONLY.changed(full_on),
            Err(MissingSwitch::Send)
        );
        let answer_on = SwitchChange {
            answer: Some(true),
            ..SwitchChange::default()
        };
        assert_eq!(
            Switches::VIEW_ONLY.changed(answer_on),
            Err(MissingSwitch::Send)
        );
        // Off and on at once over it is no way around it.
        let contrary = SwitchChange {
            send: Some(false),
            answer: Some(true),
            ..SwitchChange::default()
        };
        assert_eq!(
            Switches::NEW_PHONE.changed(contrary),
            Err(MissingSwitch::Send)
        );
        let everything = SwitchChange::raising(Raised {
            send: true,
            answer: true,
            full_access: true,
            start_stop: false,
            terminal: false,
        });
        assert_eq!(
            Switches::VIEW_ONLY.changed(everything),
            Ok(Switches {
                can_full_access: true,
                ..Switches::NEW_PHONE
            })
        );
        let refused = MissingSwitch::Answer.to_api();
        assert_eq!(refused.code, cm_proto::ErrorCode::InvalidRequest);
        assert_eq!(refused.param("needs"), Some("canAnswer"));
    }
}
