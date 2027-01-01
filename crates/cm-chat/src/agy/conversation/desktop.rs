//! What only the desktop shows of the conversation, and the commands of its panel.

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopAction, DesktopModes, DesktopOrg, DesktopPlanItem, DesktopRefresh,
    DesktopSlashCommand, DesktopUltracode, DesktopUsage,
};
use cm_chat_proto::limits::{MAX_DESKTOP_BYTES, MAX_DESKTOP_CARD_BYTES, encoded_len};
use cm_chat_proto::{ChatCommandResult, ViewerRequest};

use super::AgyConversation;
use crate::conversation::keys::Kept;
use crate::conversation::tasks::{Task, desktop_tasks};
use crate::conversation::{CommandOutcome, CommandRefused, ViewerDesktopCommand};

/// Room for the tasks' list around them.
const TASKS_ROOM: usize = 1024;

#[derive(Debug, Default)]
pub(super) struct Desktop {
    /// Counts up whenever [`AgyConversation::chat_desktop`] may give something new.
    pub(super) revision: u64,
    /// The model's list of what it has to do.
    pub(super) plan: Vec<DesktopPlanItem>,
    /// What a message can begin with.
    pub(super) commands: Vec<DesktopSlashCommand>,
    /// Tokens in the context, and how many go in.
    pub(super) used: Option<(u64, u64)>,
    /// Characters of the text streamed since the conversation was taken up.
    pub(super) stream_chars: u64,
}

impl Desktop {
    fn usage(&self) -> Option<DesktopUsage> {
        let (used, size) = self.used.filter(|(used, _)| *used > 0)?;
        let (used, size) = (used as f64, size as f64);
        Some(DesktopUsage {
            context_tokens: Some(used),
            context_window: (size > 0.0).then_some(size),
            context_percent: (size > 0.0).then(|| used / size * 100.0),
            rate_limits: Vec::new(),
            cost_usd: None,
        })
    }
}

impl AgyConversation {
    pub(super) fn on_desktop_command(&mut self, given: ViewerDesktopCommand) -> CommandOutcome {
        let ViewerDesktopCommand {
            capabilities,
            command,
            ..
        } = given;
        command.validate()?;
        command.check_rights(&capabilities)?;
        if !self.goes_by(&command.chat) {
            return Err(CommandRefused::OtherChat);
        }
        if let Some(Kept::Result(result)) = self.desktop_keys.result_of(&command.key, self.now) {
            return Ok(result);
        }
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        if !self.is_open() {
            return Err(CommandRefused::NotReady);
        }
        let outcome = match command.action {
            DesktopAction::TellNow => {
                self.person_goes_on();
                self.turn.reopen();
                self.tell_now();
                Ok(ChatCommandResult::Done)
            }
            // What the panel reads comes by itself here, and no menu holds a terminal.
            DesktopAction::Refresh {
                what: DesktopRefresh::Mcp,
            }
            | DesktopAction::Refresh { .. }
            | DesktopAction::CloseMenu => Ok(ChatCommandResult::Done),
            // `agy` has a stop for a whole turn alone.
            DesktopAction::StopTask { .. }
            | DesktopAction::SetTier { .. }
            | DesktopAction::ReconnectMcp { .. }
            | DesktopAction::SetUltracode { .. }
            | DesktopAction::SetFast { .. }
            | DesktopAction::SetOutputStyle { .. }
            | DesktopAction::SetEngine { .. }
            | DesktopAction::AnswerAppRequest { .. } => Err(CommandRefused::NotOffered),
        };
        if let Ok(result) = &outcome {
            self.desktop_keys.remember(&command.key, self.now, result);
        }
        outcome
    }

    /// Everything the panel lists, in the order it began.
    pub(super) fn tasks(&self) -> Vec<&Task> {
        let subagents = self.subagents.tasks().iter();
        let mut tasks: Vec<&Task> = subagents.chain(self.tools.commands()).collect();
        tasks.sort_by_key(|task| task.started_at);
        tasks
    }

    /// Counts up whenever [`Self::chat_desktop`] may give something new.
    pub fn desktop_revision(&self) -> u64 {
        self.desktop.revision
    }

    /// `chat.desktop`: what only the desktop shows, the panel's tasks with it.
    pub fn chat_desktop(&self) -> ChatDesktop {
        let mut view = ChatDesktop {
            chat: self.chat.clone(),
            org: DesktopOrg {
                marketplace: None,
                uses_plugin_dir: false,
                plugin_version: None,
                tier: None,
                is_managed: None,
                has_skipped_prompt: false,
            },
            base_ref: None,
            usage: self.desktop.usage(),
            context: None,
            mcp_servers: None,
            plan: self.desktop.plan.clone(),
            commands: self.desktop.commands.clone(),
            suggestion: None,
            session_cwd: Some(self.setup.cwd.clone()),
            modes: DesktopModes::default(),
            ultracode: DesktopUltracode::default(),
            announcements: None,
            attention: None,
            stream_chars: u32::try_from(self.desktop.stream_chars).unwrap_or(u32::MAX),
            tasks: Vec::new(),
            cli: None,
            outcomes: Vec::new(),
            cards: Vec::new(),
            is_clearing: false,
            next_from: None,
            compacting_since: None,
            usage_limit: self.limit.clone(),
            engine: None,
            account_dialog: None,
            lacks_tools: false,
        };
        let size = encoded_len(&view).unwrap_or(MAX_DESKTOP_BYTES);
        let room = MAX_DESKTOP_BYTES.saturating_sub(size + TASKS_ROOM);
        view.cards = self.card_inputs(room.min(MAX_DESKTOP_CARD_BYTES));
        let room = room.saturating_sub(encoded_len(&view.cards).unwrap_or(room));
        view.tasks = desktop_tasks(self.tasks(), room, &[]);
        view
    }
}
