//! What each thing a phone asks of a conversation needs of its switches, decided once for both
//! ends: the computer refuses before it acts, the phone leaves out what it may not do.
//!
//! Sending and answering act on what the phone is shown, so each needs the switch to view as
//! well: a phone that may not view cannot act blind on a conversation whose id it kept.
//!
//! Full access covers every way Claude comes to run commands without asking: a mode that does
//! (`auto`, `bypass`, and any this version does not know), and a permission answer that keeps
//! applying beyond the one call (an option the card offers, or allowing for the session, which
//! adds them all). `acceptEdits` is not one: Claude still asks before any command other than a
//! file change. But it changes files in its working folders without asking there, the project's
//! own settings, MCP servers and hooks among them, which would run commands with no answer asked:
//! so choosing it, starting in it and keeping it going need the switch to answer as well as to
//! send. The modes that need full access leave no permission request to answer either, so they
//! need the switch to answer too. `dontAsk` leaves none because it refuses instead, which is
//! stricter than `default`: it needs no more than that. Every match here names each kind, so that
//! one the chat contract adds does not slip through as harmless: nothing builds until someone
//! decides what it needs.
//!
//! What changes a conversation beyond a message needs all four switches wherever it stands: a
//! slash command, the effort, and starting a sub-session Claude asked for (`remote.md`, 第二期
//! 契約). Skipping a card needs only the switch to answer.
//!
//! Moving a permission card to the terminal leaves it to be answered there, with keys: it needs
//! what the terminal needs, every switch that acts and the terminal's own (`remote.md`, 第三期
//! 契約), in whatever mode the conversation works.

use cm_chat_proto::{
    CardAnswer, ChatAction, PermissionDecision, PermissionModeId, PlanDecision, is_slash_command,
};

use super::capability::{
    ANSWER, ANSWER_WITH_FULL_ACCESS, CHAT_TERMINAL, PhoneCapabilities, PhoneCapability, SEND,
    SEND_AND_ANSWER, SEND_AND_ANSWER_WITH_FULL_ACCESS,
};
use super::error::ApiError;

/// Whether in `mode` Claude runs commands without asking each time: only a phone with full
/// access, and the switch to answer ([`mode_needs_answer`]), may choose it, or keep Claude going
/// in it. A mode this version does not know counts as one. `acceptEdits` does not: Claude changes
/// files without asking there, but asks before any other command; it needs the switch to answer
/// only. Nor does `dontAsk`, which refuses what `default` asks about.
pub fn mode_needs_full_access(mode: PermissionModeId) -> bool {
    match mode {
        PermissionModeId::Default
        | PermissionModeId::Plan
        | PermissionModeId::AcceptEdits
        | PermissionModeId::DontAsk => false,
        PermissionModeId::Auto | PermissionModeId::Bypass | PermissionModeId::Unknown => true,
    }
}

/// Whether in `mode` Claude goes on where it would otherwise ask: it changes files without asking
/// (`acceptEdits`), so that what guards the commands they could start (settings, hooks) is no
/// answer at all, or it runs commands without asking (the modes that need full access), so that
/// no permission request is left to answer. Only a phone that may answer may choose it, or keep
/// Claude going in it. In `dontAsk` it does not go on: what `default` asks about is refused.
pub fn mode_needs_answer(mode: PermissionModeId) -> bool {
    match mode {
        PermissionModeId::AcceptEdits
        | PermissionModeId::Auto
        | PermissionModeId::Bypass
        | PermissionModeId::Unknown => true,
        PermissionModeId::Default | PermissionModeId::Plan | PermissionModeId::DontAsk => false,
    }
}

/// What one action of `chat.command` needs wherever the conversation stands: each needs view,
/// answering a card is apart from sending, and every way into running commands without asking
/// needs full access on top. In a conversation that already works that way, see
/// [`capabilities_in_mode`].
pub fn action_capabilities(action: &ChatAction) -> &'static [PhoneCapability] {
    match action {
        ChatAction::Send { text, .. } if is_slash_command(text) => SEND_AND_ANSWER_WITH_FULL_ACCESS,
        ChatAction::SetEffort { .. } => SEND_AND_ANSWER_WITH_FULL_ACCESS,
        ChatAction::Send { .. }
        | ChatAction::Stop
        | ChatAction::SetModel { .. }
        | ChatAction::Unqueue { .. }
        | ChatAction::Retry => SEND,
        ChatAction::SetMode { mode, .. } => mode_capabilities(Some(*mode)),
        ChatAction::Answer { answer, .. } => answer_capabilities(answer),
    }
}

/// What answering a card this way needs: view and answer, and full access too for an answer
/// that keeps applying and for a plan approved into a mode that needs it. Every option a card
/// offers keeps applying, even one that only switches this conversation to `acceptEdits`: the
/// answer names an option by its index, only the card says what the index is, and the request
/// is all the dispatcher has.
pub fn answer_capabilities(answer: &CardAnswer) -> &'static [PhoneCapability] {
    match answer {
        CardAnswer::Permission {
            decision, option, ..
        } => match (decision, option) {
            (PermissionDecision::Allow, None) | (PermissionDecision::Deny, None) => ANSWER,
            (PermissionDecision::Allow | PermissionDecision::Deny, Some(_))
            | (PermissionDecision::AllowSession | PermissionDecision::Unknown, _) => {
                ANSWER_WITH_FULL_ACCESS
            }
        },
        CardAnswer::SubSession { is_started: true } => SEND_AND_ANSWER_WITH_FULL_ACCESS,
        CardAnswer::Terminal => CHAT_TERMINAL,
        CardAnswer::Question { .. } | CardAnswer::SubSession { is_started: false } => ANSWER,
        CardAnswer::Plan { decision } => match decision {
            PlanDecision::Approve { then } if !mode_needs_full_access(*then) => ANSWER,
            PlanDecision::KeepPlanning { .. } => ANSWER,
            PlanDecision::Approve { .. } | PlanDecision::Unknown => ANSWER_WITH_FULL_ACCESS,
        },
        CardAnswer::Unknown => ANSWER_WITH_FULL_ACCESS,
    }
}

/// What `action` needs in a conversation that works in `current` right now: pass the more
/// demanding of the mode it is in and one it is switching to. Where Claude runs commands without
/// asking, whatever lets it carry on needs full access too: a message, which needs the switch to
/// answer as well, and every answer but a refusal. Where it changes files without asking
/// (`acceptEdits`), a message needs the switch to answer; every answer needs it anyway.
/// Stopping, taking a message out of the queue, choosing a model and switching modes need what
/// they need anywhere, so a phone can always take a conversation out of such a mode.
pub fn capabilities_in_mode(
    action: &ChatAction,
    current: PermissionModeId,
) -> &'static [PhoneCapability] {
    let anywhere = action_capabilities(action);
    if anywhere == SEND_AND_ANSWER_WITH_FULL_ACCESS
        || anywhere.contains(&PhoneCapability::ChatTerminal)
    {
        return anywhere;
    }
    if mode_needs_full_access(current) {
        return match action {
            ChatAction::Send { .. } | ChatAction::Retry => SEND_AND_ANSWER_WITH_FULL_ACCESS,
            ChatAction::Answer { answer, .. } if lets_claude_carry_on(answer) => {
                ANSWER_WITH_FULL_ACCESS
            }
            ChatAction::Answer { .. }
            | ChatAction::Stop
            | ChatAction::SetMode { .. }
            | ChatAction::SetModel { .. }
            | ChatAction::SetEffort { .. }
            | ChatAction::Unqueue { .. } => action_capabilities(action),
        };
    }
    if !mode_needs_answer(current) {
        return action_capabilities(action);
    }
    match action {
        ChatAction::Send { .. } | ChatAction::Retry => SEND_AND_ANSWER,
        ChatAction::Answer { .. }
        | ChatAction::Stop
        | ChatAction::SetMode { .. }
        | ChatAction::SetModel { .. }
        | ChatAction::SetEffort { .. }
        | ChatAction::Unqueue { .. } => action_capabilities(action),
    }
}

/// The computer's check when it carries out a phone's `chat.command`, against the conversation's
/// mode at that moment and the phone's switches at that moment. The dispatcher has checked what
/// the request alone shows; only the computer knows the mode.
pub fn check_in_mode(
    action: &ChatAction,
    current: PermissionModeId,
    granted: &PhoneCapabilities,
) -> Result<(), ApiError> {
    granted.require(capabilities_in_mode(action, current))
}

/// The computer's check when it starts a phone's conversation in `mode`: the one `chat.start`
/// names, or the account's own default when it names none.
pub fn check_start_mode(
    mode: PermissionModeId,
    granted: &PhoneCapabilities,
) -> Result<(), ApiError> {
    granted.require(mode_capabilities(Some(mode)))
}

/// The mode a conversation a phone takes up again (`chat.resume`) runs in: the one it `last` ran
/// in when this phone may start in it, full access (`bypass`) only once the phone asked the
/// person (`confirmed`); else the CLI's `default`, as when nothing is known of it. Never a mode
/// left to the account's own launch, so that the computer can say which one it is.
pub fn resume_mode(
    last: Option<PermissionModeId>,
    granted: &PhoneCapabilities,
    confirmed: bool,
) -> PermissionModeId {
    match last {
        Some(PermissionModeId::Unknown) | None => PermissionModeId::Default,
        Some(PermissionModeId::Bypass) if !confirmed => PermissionModeId::Default,
        Some(mode) if check_start_mode(mode, granted).is_ok() => mode,
        Some(_) => PermissionModeId::Default,
    }
}

fn lets_claude_carry_on(answer: &CardAnswer) -> bool {
    match answer {
        CardAnswer::Permission { decision, .. } => *decision != PermissionDecision::Deny,
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { .. },
        } => false,
        CardAnswer::Plan { .. }
        | CardAnswer::Question { .. }
        | CardAnswer::SubSession { .. }
        | CardAnswer::Terminal
        | CardAnswer::Unknown => true,
    }
}

/// What starting in or switching to `mode` needs. With `None` the account's default is used,
/// which only the computer knows: it checks that one with [`check_start_mode`].
pub(crate) fn mode_capabilities(mode: Option<PermissionModeId>) -> &'static [PhoneCapability] {
    match mode {
        Some(mode) if mode_needs_full_access(mode) => SEND_AND_ANSWER_WITH_FULL_ACCESS,
        Some(mode) if mode_needs_answer(mode) => SEND_AND_ANSWER,
        Some(_) | None => SEND,
    }
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
