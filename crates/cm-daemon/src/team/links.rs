//! What a team task carries of phase 2 (`TeamJobPlace`'s flow, `docs/team-dispatch.md`〈第 2
//! 階段〉) kept across restarts: its cross review, what it reviews, its escalation and what it
//! integrates (`team_job_links`, [`Team::keep_links`]), and its merge item (`team_merge_queue`,
//! which the merge queue writes itself). [`Team::recall_links`] puts them back on the board as
//! the daemon starts, before the scheduler's first pass.

use cm_proto::TeamJobFlow;
use cm_store::TeamJobLinksRecord;
use jiff::Timestamp;

use super::Team;

impl Team {
    /// Keeps the task's `review`, `reviews`, `escalation` and `integrates` as its board entry
    /// holds them; false when that failed. Whoever changes one calls it (parts A2 and B2).
    #[allow(
        dead_code,
        reason = "called by parts A2 and B2 of docs/team-dispatch.md〈第 2 階段〉"
    )]
    pub(in crate::team) async fn keep_links(&self, id: &str) -> bool {
        let Some(flow) = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref().map(|place| place.flow.clone()))
        else {
            return false;
        };
        let Some(record) = links_record(id, &flow, Timestamp::now()) else {
            tracing::warn!(job = id, "could not encode a task's links");
            return false;
        };
        let kept = self
            .store
            .call(move |store| store.save_team_job_links(&record))
            .await;
        if let Err(error) = &kept {
            tracing::warn!(job = id, code = %error.code, "could not keep a task's links");
        }
        kept.is_ok()
    }

    /// Puts the kept links and merge items on the team tasks read when the daemon started;
    /// what this version cannot read is left out.
    pub(in crate::team) async fn recall_links(&self) {
        let read = self
            .store
            .call(|store| Ok((store.all_team_job_links()?, store.all_team_merge_items()?)))
            .await;
        let (links, items) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the tasks' links");
                return;
            }
        };
        let mut board = self.board();
        for record in links {
            if let Some(place) = board
                .get_mut(&record.job)
                .and_then(|entry| entry.job.place.as_mut())
            {
                let merge = place.flow.merge.take();
                place.flow = flow_of(&record);
                place.flow.merge = merge;
            }
        }
        for record in items {
            let job = record.job.clone();
            if let Some(place) = board
                .get_mut(&job)
                .and_then(|entry| entry.job.place.as_mut())
            {
                place.flow.merge = crate::teams::integration::item_view(record);
            }
        }
    }
}

/// The row that keeps `flow` (its merge apart); `None` when a body could not be encoded.
fn links_record(job: &str, flow: &TeamJobFlow, at: Timestamp) -> Option<TeamJobLinksRecord> {
    fn encoded<T: serde::Serialize>(value: Option<&T>) -> Result<Option<String>, ()> {
        value.map(serde_json::to_string).transpose().map_err(|_| ())
    }
    Some(TeamJobLinksRecord {
        job: job.to_owned(),
        review: encoded(flow.review.as_ref()).ok()?,
        reviews: encoded(flow.reviews.as_ref()).ok()?,
        escalation: encoded(flow.escalation.as_ref()).ok()?,
        integrates: encoded(flow.integrates.as_ref()).ok()?,
        updated_at: at,
    })
}

/// The flow a row keeps (no merge); a body this version cannot read is left out.
fn flow_of(record: &TeamJobLinksRecord) -> TeamJobFlow {
    fn decoded<T: serde::de::DeserializeOwned>(text: Option<&str>) -> Option<T> {
        text.and_then(|text| serde_json::from_str(text).ok())
    }
    TeamJobFlow {
        merge: None,
        review: decoded(record.review.as_deref()),
        reviews: decoded(record.reviews.as_deref()),
        escalation: decoded(record.escalation.as_deref()),
        integrates: decoded(record.integrates.as_deref()),
    }
}

// The team fixture runs scripted helpers with Mac paths.
#[cfg(all(test, unix))]
mod tests {
    use cm_proto::{
        TeamEscalation, TeamIntegrateCause, TeamIntegrates, TeamMemberName, TeamMemberRef,
        TeamReviewLink, TeamReviewVerdict,
    };
    use cm_store::{TeamGoalRecord, TeamIntegrationRecord, TeamMergeItemRecord};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::team::roles::pack::tests::role_task;
    use crate::team::tests::fixture;

    fn flow() -> TeamJobFlow {
        TeamJobFlow {
            merge: None,
            review: Some(TeamReviewLink {
                reviewer: TeamMemberName {
                    worker: TeamMemberRef::Agent("a0001".into()),
                    name: "Codex".into(),
                },
                job: Some("t0009".into()),
                round: 2,
                verdict: Some(TeamReviewVerdict::Changes),
                same_engine: false,
                at: Timestamp::UNIX_EPOCH,
            }),
            reviews: None,
            escalation: Some(TeamEscalation {
                level: 2,
                rejections: 1,
                from: None,
                at: Timestamp::UNIX_EPOCH,
            }),
            integrates: Some(TeamIntegrates {
                job: "t0002".into(),
                commit: "a".repeat(40),
                cause: TeamIntegrateCause::Conflict,
                round: 1,
            }),
        }
    }

    #[tokio::test]
    async fn a_tasks_links_and_merge_outlive_the_daemon() {
        let fixture = fixture().await;
        role_task(&fixture, "t0001").await;
        let kept = flow();
        fixture
            .team
            .change("t0001", false, |entry| {
                entry.job.place.as_mut().unwrap().flow = kept.clone();
            })
            .await;
        assert!(fixture.team.keep_links("t0001").await);

        // The merge queue keeps the task's merge item in its own table.
        let team = fixture.team.job("t0001").unwrap().place.unwrap().team;
        fixture
            .team
            .store
            .call(move |store| {
                store.save_team_goal(&TeamGoalRecord {
                    id: "oaaaaa".into(),
                    team: team.clone(),
                    title: "Goal".into(),
                    folder: "/repo".into(),
                    session: None,
                    lead: None,
                    state: "idle".into(),
                    is_archived: false,
                    lead_changes: "[]".into(),
                    created_at: Timestamp::UNIX_EPOCH,
                    updated_at: Timestamp::UNIX_EPOCH,
                })?;
                store.save_team_integration(&TeamIntegrationRecord {
                    team,
                    goal: "oaaaaa".into(),
                    repository: "/repo".into(),
                    branch: "cm/goal/oaaaaa".into(),
                    base: "b".repeat(40),
                    head: None,
                    work_branch: None,
                    synced: None,
                    worktree: None,
                    state: "idle".into(),
                    problem: None,
                    note: None,
                    last_check: None,
                    final_rounds: 0,
                    landed: None,
                    created_at: Timestamp::UNIX_EPOCH,
                    updated_at: Timestamp::UNIX_EPOCH,
                })?;
                store.save_team_merge_item(&TeamMergeItemRecord {
                    job: "t0001".into(),
                    goal: "oaaaaa".into(),
                    repository: "/repo".into(),
                    state: "queued".into(),
                    commit: "c".repeat(40),
                    queued_at: Timestamp::UNIX_EPOCH,
                    at: Timestamp::UNIX_EPOCH,
                    conflict_files: Vec::new(),
                    integration_job: None,
                    rounds: 0,
                    merge_commit: None,
                    note: None,
                })
            })
            .await
            .unwrap();

        fixture
            .team
            .change("t0001", false, |entry| {
                entry.job.place.as_mut().unwrap().flow = TeamJobFlow::default();
            })
            .await;
        fixture.team.recall_links().await;
        let flow = fixture.team.job("t0001").unwrap().place.unwrap().flow;
        assert_eq!(flow.review, kept.review);
        assert_eq!(flow.escalation, kept.escalation);
        assert_eq!(flow.integrates, kept.integrates);
        let merge = flow.merge.unwrap();
        assert_eq!(merge.state, cm_proto::TeamMergeState::Queued);
        assert_eq!(merge.commit, "c".repeat(40));
        assert!(!fixture.team.keep_links("nope").await);
    }

    #[test]
    fn an_empty_flow_keeps_no_row() {
        let record = links_record("t0001", &TeamJobFlow::default(), Timestamp::UNIX_EPOCH).unwrap();
        assert_eq!(flow_of(&record), TeamJobFlow::default());
        let kept = flow();
        let record = links_record("t0001", &kept, Timestamp::UNIX_EPOCH).unwrap();
        assert_eq!(
            flow_of(&record),
            TeamJobFlow {
                merge: None,
                ..kept
            }
        );
    }
}
