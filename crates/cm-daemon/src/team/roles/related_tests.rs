use cm_model::InstanceId;
use cm_proto::{
    MAX_RELATED_TASKS, TeamChangedFile, TeamJobPlace, TeamJobState, TeamMemberName, TeamMemberRef,
    TeamWaitReason, TeamWaiting,
};
use jiff::Timestamp;

use super::*;
use crate::team::board::Entry;
use crate::team::board::tests::entry;
use crate::team::git::Outcome;

const TEAM: &str = "gabc12";

struct Bench {
    board: Board,
    leader: InstanceId,
    helper: InstanceId,
}

impl Bench {
    fn new() -> Self {
        Self {
            board: Board::default(),
            leader: InstanceId::generate(),
            helper: InstanceId::generate(),
        }
    }

    /// A task of `team`'s coding role in `state`, changing `files`.
    fn task(&mut self, id: &str, team: &str, state: TeamJobState, files: &[&str]) -> &mut Entry {
        let mut task = entry(id, self.leader, self.helper, state);
        task.job.title = format!("Task {id}");
        task.job.place = Some(TeamJobPlace {
            team: team.into(),
            role: Some("coding".into()),
            goal: None,
            progress: None,
            handovers: 0,
            is_legacy: false,
            work: None,
            placement: None,
            flow: cm_proto::TeamJobFlow::default(),
        });
        task.outcome = Some(Outcome {
            files: files
                .iter()
                .map(|path| TeamChangedFile {
                    path: (*path).into(),
                    added: Some(1),
                    removed: Some(0),
                })
                .collect(),
            ..Outcome::default()
        });
        self.board.insert(task);
        self.board.get_mut(id).unwrap()
    }
}

fn ids(tasks: &[TeamRelatedTask]) -> Vec<&str> {
    tasks.iter().map(|task| task.job.as_str()).collect()
}

#[test]
fn tasks_in_the_same_repository_come_those_changing_the_same_folders_first() {
    let mut bench = Bench::new();
    let working = TeamJobState::Working;
    bench.task(
        "t0001",
        TEAM,
        working,
        &["src/team/a.rs", "src/team/b.rs", "README.md"],
    );
    bench.task("t0002", TEAM, working, &["src/team/c.rs"]);
    bench.task("t0003", TEAM, TeamJobState::Queued, &["src/ui/x.ts"]);
    bench.task("t0004", TEAM, TeamJobState::Review, &[]);
    bench
        .task("t0005", TEAM, working, &["src/team/a.rs"])
        .job
        .folder = "/Users/me/other".into();
    bench.task("t0006", "gother", working, &["src/team/a.rs"]);
    bench.task("t0007", TEAM, TeamJobState::Done, &["src/team/a.rs"]);
    let step = bench.task("t0008", TEAM, working, &["Cargo.toml", "src/team/z.rs"]);
    step.job.step = Some("Ran `curl -H 'Authorization: Bearer abcdefghijklmnop12345'`".into());

    let related = related(&bench.board, "t0001").unwrap();
    assert_eq!(related.job, "t0001");
    assert_eq!(
        ids(&related.same_folder),
        ["t0008", "t0002", "t0003", "t0004"]
    );
    let paths: Vec<&[String]> = related
        .same_folder
        .iter()
        .map(|task| task.shared_paths.as_slice())
        .collect();
    assert_eq!(
        paths,
        [
            &["src/team".to_owned(), ".".to_owned()][..],
            &["src/team".to_owned()][..],
            &["src".to_owned()][..],
            &[][..],
        ]
    );
    let first = &related.same_folder[1];
    assert_eq!(first.title, "Task t0002");
    assert_eq!(first.role.as_deref(), Some("coding"));
    assert_eq!(
        first.worker,
        Some(TeamMemberName {
            worker: TeamMemberRef::Account(bench.helper),
            name: "Helper".into(),
        })
    );
    assert_eq!(first.state, TeamJobState::Working);
    assert_eq!(
        related.same_folder[0].step, None,
        "a secret step is left out"
    );
    assert!(related.waiting_on_me.is_empty() && related.upstream.is_empty());
}

#[test]
fn dependencies_both_ways_and_upstream_reports_cut_short() {
    let mut bench = Bench::new();
    bench
        .task("t0001", TEAM, TeamJobState::Working, &[])
        .job
        .depends_on = vec!["t0009".into(), "t0010".into(), "t0099".into()];
    let report = format!(
        "## What I did\nGITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789\n{}",
        "Wrote the parser. ".repeat(100)
    );
    bench
        .task("t0009", TEAM, TeamJobState::Done, &[])
        .job
        .summary = Some(report);
    bench.task("t0010", "gother", TeamJobState::Done, &[]);
    let until = Timestamp::from_second(1_000).unwrap();
    let waiting = bench.task("t0011", TEAM, TeamJobState::Queued, &[]);
    waiting.job.depends_on = vec!["t0001".into()];
    waiting.job.waiting = Some(TeamWaiting {
        reason: TeamWaitReason::WorkerResting,
        jobs: Vec::new(),
        until: Some(until),
        rest: None,
        window: None,
        worker: None,
    });
    bench
        .task("t0012", TEAM, TeamJobState::Done, &[])
        .job
        .depends_on = vec!["t0001".into()];

    let related = related(&bench.board, "t0001").unwrap();
    assert_eq!(
        ids(&related.upstream),
        ["t0009"],
        "the team's own, in order"
    );
    let summary = related.upstream[0].summary.as_deref().unwrap();
    assert!(summary.starts_with("## What I did\nWrote the parser."));
    assert!(!summary.contains("ghp_"));
    assert_eq!(summary.chars().count(), 500);
    assert!(summary.ends_with('…'));
    assert_eq!(ids(&related.waiting_on_me), ["t0011"], "unfinished only");
    assert_eq!(related.waiting_on_me[0].until, Some(until));
    assert_eq!(related.waiting_on_me[0].summary, None);
    assert_eq!(ids(&related.same_folder), ["t0011"]);
}

#[test]
fn only_tasks_of_a_team_have_neighbours_and_lists_are_capped() {
    let mut bench = Bench::new();
    assert!(related(&bench.board, "t0001").is_none());
    bench.board.insert(entry(
        "t0001",
        bench.leader,
        bench.helper,
        TeamJobState::Working,
    ));
    assert!(related(&bench.board, "t0001").is_none(), "no team");
    bench.task("t0002", TEAM, TeamJobState::Working, &["src/a.rs"]);
    for n in 0..30 {
        bench.task(
            &format!("t1{n:03}"),
            TEAM,
            TeamJobState::Queued,
            &["src/b.rs"],
        );
    }
    let related = related(&bench.board, "t0002").unwrap();
    assert_eq!(related.same_folder.len(), MAX_RELATED_TASKS);
    assert_eq!(related.same_folder[0].job, "t1000");
    assert_eq!(related.same_folder[0].shared_paths, ["src"]);
}
