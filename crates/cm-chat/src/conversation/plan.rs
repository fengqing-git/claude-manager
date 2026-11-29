//! An approved plan goes on in the mode the person chose. The CLI's answer to a plan carries no
//! mode, so once the plan's call has ended well, and nothing beneath overruled it, the mode is
//! switched as the menu switches it; past 15 s the person is told to switch it themselves
//! (`plan/planFollowUp.ts`).

use cm_chat_proto::{CardState, ItemBody, PermissionModeId, ToolState, notice};

use super::Conversation;
use super::switch::mode_word;
use super::timers::Purpose;

const SWITCH_WAIT_MS: u64 = 15_000;
const FOOTER_WAIT_MS: u64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The plan's own call still runs.
    Call,
    /// The CLI redraws its footer a moment after it leaves plan mode.
    Footer,
    Switching,
}

#[derive(Debug, Clone)]
pub(super) struct PlanFollow {
    card: String,
    then: PermissionModeId,
    stage: Stage,
    /// The person was told to switch themselves: no key is pressed behind their back.
    is_late: bool,
}

impl Conversation {
    pub(super) fn begin_plan_follow(&mut self, card: &str, then: PermissionModeId) {
        self.plan_follow = Some(PlanFollow {
            card: card.to_owned(),
            then,
            stage: Stage::Call,
            is_late: false,
        });
        self.start_timer(Purpose::PlanDeadline, SWITCH_WAIT_MS);
        self.check_plan_follow();
    }

    /// Whether the approved plan went through: none while its call still runs.
    fn plan_outcome(&self, card: &str) -> Option<bool> {
        let position = self.items.iter().position(|entry| entry.item.id == card)?;
        let entry = self.items.iter().nth(position)?;
        let is_standing = matches!(
            &entry.item.body,
            ItemBody::Card(card) if matches!(card.state, CardState::Answered { .. })
        );
        if !is_standing {
            return Some(false);
        }
        let (tool, _) = self.card_tool(card)?;
        let is_call = |entry: &&super::items::Entry| matches!(&entry.item.body, ItemBody::Tool(call) if call.name == tool);
        let call = self
            .items
            .iter()
            .take(position)
            .rev()
            .find(is_call)
            .or_else(|| self.items.iter().skip(position + 1).find(is_call))?;
        match &call.item.body {
            ItemBody::Tool(call) if call.state == ToolState::Running => None,
            ItemBody::Tool(call) => Some(call.state == ToolState::Done),
            _ => Some(false),
        }
    }

    pub(super) fn check_plan_follow(&mut self) {
        let Some(follow) = &self.plan_follow else {
            return;
        };
        if follow.stage != Stage::Call {
            return;
        }
        match self.plan_outcome(&follow.card.clone()) {
            None => {}
            Some(false) => {
                self.plan_follow = None;
                self.timers.cancel(Purpose::PlanDeadline);
            }
            Some(true) => {
                if let Some(follow) = &mut self.plan_follow {
                    follow.stage = Stage::Footer;
                }
                if self.has_left_plan() {
                    self.switch_after_plan();
                } else {
                    self.start_timer(Purpose::PlanFooter, FOOTER_WAIT_MS);
                }
            }
        }
    }

    fn has_left_plan(&self) -> bool {
        self.controls
            .observed_mode
            .is_some_and(|mode| mode != PermissionModeId::Plan)
    }

    pub(super) fn plan_footer_seen(&mut self) {
        let is_waiting = self
            .plan_follow
            .as_ref()
            .is_some_and(|follow| follow.stage == Stage::Footer);
        if is_waiting && self.has_left_plan() {
            self.switch_after_plan();
        }
    }

    pub(super) fn plan_footer_waited(&mut self) {
        if self
            .plan_follow
            .as_ref()
            .is_some_and(|follow| follow.stage == Stage::Footer)
        {
            self.switch_after_plan();
        }
    }

    fn switch_after_plan(&mut self) {
        self.timers.cancel(Purpose::PlanFooter);
        let Some(follow) = &mut self.plan_follow else {
            return;
        };
        if follow.is_late {
            self.plan_follow = None;
            return;
        }
        follow.stage = Stage::Switching;
        let then = follow.then;
        if self.launched_mode == PermissionModeId::Bypass || self.controls.mode_switch.is_some() {
            self.plan_mode_switched(then, false);
        } else {
            self.begin_mode_switch(then, true);
        }
    }

    pub(super) fn plan_mode_switched(&mut self, mode: PermissionModeId, is_done: bool) {
        let Some(follow) = self.plan_follow.take() else {
            return;
        };
        self.timers.cancel(Purpose::PlanDeadline);
        if !is_done && !follow.is_late {
            self.add_notice(notice::PLAN_MODE_FAILED, mode_word(mode));
        }
    }

    pub(super) fn plan_deadline_passed(&mut self) {
        let Some(follow) = &mut self.plan_follow else {
            return;
        };
        if follow.is_late {
            return;
        }
        follow.is_late = true;
        let (then, stage) = (follow.then, follow.stage);
        if stage != Stage::Switching {
            self.plan_follow = None;
            self.timers.cancel(Purpose::PlanFooter);
        }
        self.add_notice(notice::PLAN_MODE_FAILED, mode_word(then));
    }
}
