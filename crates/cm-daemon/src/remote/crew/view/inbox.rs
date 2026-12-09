//! What waits for the person (`crew.inbox`), 駕駛員's questions on its goal, and one day of a
//! project (`crew.digest`), as a phone reads them. A command shows only on the cards that decide
//! on it: a member's request to run one, and a hand-in 駕駛員 waits on.

use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_ASK_BYTES, CREW_ASK_OPTION_BYTES, CREW_LINE_BYTES, CREW_QUESTION_BYTES,
    MAX_CREW_ASK_OPTIONS,
};

use super::text::Places;
use super::{View, name_of, words, worker::quota, worker_name};

/// Usage windows of one worker on a day's page.
const MAX_WINDOWS: usize = 12;

impl View {
    pub(super) fn ask(&self, ask: &local::CrewAsk, places: &Places) -> phone::CrewAsk {
        let local::CrewAsk {
            id,
            goal,
            task,
            kind,
            text,
            options,
            recommended,
            at,
            // Only at the computer.
            urgency: _,
            due: _,
            reminded: _,
        } = ask;
        phone::CrewAsk {
            id: id.clone(),
            goal: goal.clone(),
            task: task.clone(),
            kind: words::ask_kind(*kind),
            text: places.text(text, CREW_ASK_BYTES),
            options: options
                .iter()
                .take(MAX_CREW_ASK_OPTIONS)
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES))
                .collect(),
            recommended: recommended
                .as_deref()
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES)),
            at: *at,
        }
    }

    /// Places an item of `project` may name: its task's worktree too, while it is open.
    fn places_of_item(&self, project: &str, task: Option<&str>) -> Places {
        let worktree = task
            .and_then(|task| self.crew.open_view(task))
            .and_then(|task| task.worktree);
        self.places_in(project).and_worktree(worktree.as_deref())
    }

    pub(crate) fn inbox_item(
        &self,
        project: &str,
        item: &local::CrewInboxItem,
    ) -> phone::CrewInboxItem {
        let local::CrewInboxItem {
            key,
            kind,
            goal,
            task,
            title,
            worker,
            text,
            detail,
            options,
            recommended,
            id,
            folder,
            at,
            // Only at the computer: a member's own words for a command and 駕駛員's advice on it
            // are not a phone's to read.
            urgency: _,
            due: _,
            summary: _,
            passed_on: _,
        } = item;
        let places = self.places_of_item(project, task.as_deref());
        let most = match kind {
            local::CrewInboxKind::Ask | local::CrewInboxKind::Report => CREW_ASK_BYTES,
            _ => CREW_QUESTION_BYTES,
        };
        let decides = matches!(
            kind,
            local::CrewInboxKind::Approval | local::CrewInboxKind::HandIn
        );
        phone::CrewInboxItem {
            key: name_of(key),
            kind: words::inbox_kind(*kind),
            goal: goal.clone(),
            task: task.clone(),
            title: title
                .as_deref()
                .map(|title| places.line(title, CREW_LINE_BYTES)),
            worker: worker.as_ref().map(worker_name),
            text: text.as_deref().map(|text| places.text(text, most)),
            command: detail
                .as_deref()
                .filter(|_| decides)
                .map(phone::CrewCommandText::of),
            options: options
                .iter()
                .take(MAX_CREW_ASK_OPTIONS)
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES))
                .collect(),
            recommended: recommended
                .as_deref()
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES)),
            id: id.clone(),
            folder: folder.as_ref().map(|folder| self.wider(folder)),
            at: *at,
        }
    }

    /// A day's page whole; the method pages it.
    pub(crate) fn digest(&self, digest: &local::CrewDigest) -> phone::CrewDigest {
        let local::CrewDigest {
            project,
            day,
            from,
            to,
            merged,
            returned,
            working,
            waiting,
            boss,
            quota: quotas,
        } = digest;
        let places = self.places_in(project);
        let entries = |entries: &[local::CrewDigestEntry]| {
            entries
                .iter()
                .map(|entry| digest_entry(entry, &places))
                .collect()
        };
        phone::CrewDigest {
            project: project.clone(),
            day: words::day(*day),
            from: *from,
            to: *to,
            merged: entries(merged),
            returned: entries(returned),
            working: entries(working),
            waiting: entries(waiting),
            boss: boss
                .iter()
                .map(|item| self.inbox_item(project, item))
                .collect(),
            quota: quotas
                .iter()
                .map(|one| phone::CrewDigestQuota {
                    worker: super::worker(&one.worker),
                    name: name_of(&one.name),
                    windows: one.windows.iter().take(MAX_WINDOWS).map(quota).collect(),
                    holds_new_starts: one.holds_new_starts,
                })
                .collect(),
            next: None,
        }
    }
}

fn digest_entry(entry: &local::CrewDigestEntry, places: &Places) -> phone::CrewDigestEntry {
    let local::CrewDigestEntry {
        task,
        goal,
        title,
        reference,
        member_name,
        at,
        how,
        reason,
    } = entry;
    phone::CrewDigestEntry {
        task: task.clone(),
        goal: goal.clone(),
        title: places.line(title, CREW_LINE_BYTES),
        reference: reference.as_deref().map(name_of),
        member_name: name_of(member_name),
        at: *at,
        how: how.map(words::closed),
        reason: reason
            .as_deref()
            .map(|reason| places.plain(reason, CREW_LINE_BYTES)),
    }
}
