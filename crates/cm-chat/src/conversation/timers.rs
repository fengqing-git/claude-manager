//! The timers a conversation asked for, by what each is for. One that is no longer wanted is
//! forgotten here; when it goes off anyway it is ignored.

use std::collections::BTreeMap;

use super::effects::TimerId;

/// What a timer is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Streamed text waits this long to be numbered with what follows it.
    Flush,
    /// The bridge has this long to say `ready`.
    Ready,
    /// A prompt handed over has this long to start a turn.
    Handover,
    /// The CLI has this long to tell of an Enter; then the box is looked at, or Enter comes again.
    Untold,
    /// The same of a message whose words are gone from the box, before it goes in anew.
    Missing,
    /// A step of the message being typed in.
    Delivery,
    /// A press of Shift+Tab has this long to change the footer.
    ModePress,
    /// The footer has this long to show a mode nobody named.
    FirstMode,
    ModelAnswer,
    EffortAnswer,
    /// After a turn, a switch asked for by the conversation's opener lets the CLI's own queue go
    /// first for this long.
    SwitchRest,
    /// An approved plan has this long to have its mode set.
    PlanDeadline,
    /// The CLI redraws its footer a moment after leaving plan mode.
    PlanFooter,
    /// An Ultracode switch waits this long for the CLI, from when it is idle.
    UltracodeAnswer,
    /// A reply no switch waited for is taken up from the screen this long.
    UltracodeFollow,
    FastAnswer,
    StyleAnswer,
    /// One stop of a task, by its number.
    TaskStop(u32),
    /// One reconnect of MCP servers, by its number.
    McpReconnect(u32),
    /// A `claude` started again has this long to say `hello`.
    Relaunch,
    /// A menu closed with Esc: the message it turned away goes again after this.
    MenuClose,
    /// A message for the next step the box would not take goes again after this.
    NextStep,
    /// The next rung of the ladder for an unread message, or a stop asked for again.
    Reach,
    /// What a turn's end left unread is looked after next.
    Settle,
    /// A stopped compaction has this long to be over.
    Compaction,
}

#[derive(Debug, Default)]
pub(crate) struct Timers {
    next: u64,
    waiting: BTreeMap<TimerId, Purpose>,
}

impl Timers {
    pub(crate) fn start(&mut self, purpose: Purpose) -> TimerId {
        self.next += 1;
        let id = TimerId(self.next);
        self.waiting.insert(id, purpose);
        id
    }

    /// Forgets every timer for `purpose`.
    pub(crate) fn cancel(&mut self, purpose: Purpose) {
        self.waiting.retain(|_, waiting| *waiting != purpose);
    }

    pub(crate) fn cancel_all(&mut self) {
        self.waiting.clear();
    }

    /// What a timer that went off was for, once.
    pub(crate) fn fire(&mut self, id: TimerId) -> Option<Purpose> {
        self.waiting.remove(&id)
    }
}
