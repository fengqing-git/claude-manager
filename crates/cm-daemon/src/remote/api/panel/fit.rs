//! A panel within one answer.

use cm_chat_proto::limits::encoded_len;
use cm_remote::api::limits::MAX_BODY_BYTES;
use cm_remote::api::{ChatPanel, PanelTaskState};

/// Room in one answer for what goes around the panel.
const AROUND: usize = 1024;

fn fits(panel: &ChatPanel) -> bool {
    encoded_len(panel).is_ok_and(|len| len + AROUND <= MAX_BODY_BYTES)
}

/// Within one answer: the oldest finished tasks go first, then the cards' inputs, oldest first;
/// then, for a panel no conversation should come to, the running tasks and the lists. `isCut`
/// says something went.
pub(crate) fn fit(panel: &mut ChatPanel) {
    while !fits(panel) {
        panel.is_cut = true;
        if let Some(at) = panel
            .tasks
            .iter()
            .position(|task| task.state != PanelTaskState::Running)
        {
            panel.tasks.remove(at);
        } else if !panel.cards.is_empty() {
            panel.cards.remove(0);
        } else if !panel.tasks.is_empty() {
            panel.tasks.remove(0);
        } else if !panel.commands.is_empty() {
            panel.commands.truncate(panel.commands.len() / 2);
        } else if !panel.plan.is_empty() {
            panel.plan.truncate(panel.plan.len() / 2);
        } else if panel.announcements.take().is_none()
            && panel.mcp_servers.take().is_none()
            && panel.context.take().is_none()
            && panel.suggestion.take().is_none()
        {
            return;
        }
    }
}
