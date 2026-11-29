//! A team's activity feed (即時動態): who started, checked in, asked, reported, handed over or
//! waits, newest last, told as it happens (`teams.activity`) and read a page at a time. Part A
//! keeps it (`team_activity`, the latest 2,000 lines of a team).

use cm_proto::{
    MAX_ACTIVITY_TEXT_CHARS, TeamActivity, TeamActivityPage, TeamActivityQuery, TeamActivityWhat,
    TeamMemberName,
};
use jiff::Timestamp;

use super::super::Team;
use super::place::team_of;

/// One line to add, without its number and time.
pub(in crate::team) struct Line {
    pub(in crate::team) role: Option<String>,
    pub(in crate::team) job: Option<String>,
    pub(in crate::team) goal: Option<String>,
    pub(in crate::team) worker: Option<TeamMemberName>,
    pub(in crate::team) what: TeamActivityWhat,
}

impl Team {
    /// Adds `line` to `team`'s feed; part A tells the app. One that cannot be kept is only
    /// logged: the feed is what happened, never a reason for the work to stop.
    pub(in crate::team) async fn add_activity(&self, team: &str, line: Line) {
        let entry = TeamActivity {
            seq: 0,
            at: Timestamp::now(),
            role: line.role,
            job: line.job,
            goal: line.goal,
            worker: line.worker,
            what: line.what,
        };
        // One line at a time, so the feed keeps the order things happened in.
        let _adding = self.roles.adding.lock().await;
        if let Err(error) =
            crate::teams::data::append_activity(&self.store, &self.events, team, vec![entry]).await
        {
            tracing::warn!(team, code = %error.code, "could not keep an activity line");
        }
    }

    /// Adds a line about task `job` (its role, goal and member as the board has them) to its
    /// team's feed; nothing for a task of no team.
    pub(in crate::team) async fn add_job_activity(&self, job: &str, what: TeamActivityWhat) {
        let found = self.board().get(job).and_then(|entry| {
            let team = team_of(&entry.job)?.to_owned();
            let place = entry.job.place.as_ref()?;
            let worker = super::super::finish::worker_key(entry).map(|worker| TeamMemberName {
                worker: (&worker).into(),
                name: entry.job.helper_name.clone(),
            });
            Some((team, place.role.clone(), place.goal.clone(), worker))
        });
        let Some((team, role, goal, worker)) = found else {
            return;
        };
        self.add_activity(
            &team,
            Line {
                role,
                job: Some(job.to_owned()),
                goal,
                worker,
                what,
            },
        )
        .await;
    }

    /// The newest entries before `query.before`, oldest first.
    pub(in crate::team) async fn activity_page(
        &self,
        query: &TeamActivityQuery,
    ) -> Result<TeamActivityPage, cm_proto::ApiError> {
        crate::teams::data::activity_page(&self.store, &query.team, query.before, query.limit).await
    }

    /// The latest `count` entries of `team`, oldest first; none when they cannot be read.
    pub(in crate::team) async fn recent_activity(
        &self,
        team: &str,
        count: u32,
    ) -> Vec<TeamActivity> {
        self.activity_page(&TeamActivityQuery {
            team: team.to_owned(),
            before: None,
            limit: Some(count),
        })
        .await
        .map(|page| page.entries)
        .unwrap_or_default()
    }
}

impl Team {
    /// What the end of a run of a team's task tells the feed: its report, that it failed or
    /// was cancelled, or that it waits for its member's usage to reset.
    pub(in crate::team) async fn note_run_end(&self, job: &str, state: cm_proto::TeamJobState) {
        use cm_proto::TeamJobState;
        let what = {
            let board = self.board();
            let Some(entry) = board.get(job).filter(|entry| entry.role().is_some()) else {
                return;
            };
            match (state, &entry.note) {
                (TeamJobState::Review, _) => TeamActivityWhat::Reported {
                    summary: member_line(entry.job.summary.as_deref().unwrap_or_default()),
                },
                (TeamJobState::Failed, _) => TeamActivityWhat::Failed,
                (TeamJobState::Cancelled, _) => TeamActivityWhat::Cancelled,
                (
                    TeamJobState::Queued,
                    Some(super::super::note::Note::LimitWait { until, window, .. }),
                ) => TeamActivityWhat::LimitWait {
                    window: window.unwrap_or(cm_proto::TeamQuotaWindow::FiveHour),
                    until: Some(*until),
                },
                _ => return,
            }
        };
        self.add_job_activity(job, what).await;
    }
}

/// A member's words for the feed: without lines that look like a secret, one short paragraph.
pub(in crate::team) fn member_line(text: &str) -> String {
    member_text(&super::secrets::strip(text).0)
}

/// Member-written text as the feed keeps it: one paragraph of at most
/// [`MAX_ACTIVITY_TEXT_CHARS`] characters.
pub(in crate::team) fn member_text(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX_ACTIVITY_TEXT_CHARS {
        return flat;
    }
    let mut cut: String = flat.chars().take(MAX_ACTIVITY_TEXT_CHARS - 1).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_text_is_one_short_paragraph() {
        assert_eq!(member_text("  did\n\nthe  thing "), "did the thing");
        let long = "x".repeat(MAX_ACTIVITY_TEXT_CHARS + 10);
        let cut = member_text(&long);
        assert_eq!(cut.chars().count(), MAX_ACTIVITY_TEXT_CHARS);
        assert!(cut.ends_with('…'));
    }
}
