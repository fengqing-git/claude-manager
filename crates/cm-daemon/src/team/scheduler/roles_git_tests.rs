//! The account that makes an agent's worktree is picked when the task starts, not kept with
//! it: the goal's lead, a 監工 of the team, then any account of the team that can change the
//! folder. Whoever handed the task out may be gone.

use super::*;

fn codex(bench: &mut Bench) -> WorkerKey {
    bench.world.agents.insert(
        "a0001".into(),
        AgentSlot {
            id: "a0001".into(),
            name: "Codex".into(),
            kind: HostAgentKind::Codex,
            model: None,
            effort: None,
            concurrency: 2,
            is_available: true,
        },
    );
    let key = WorkerKey::Agent("a0001".into());
    bench.role_mut("coding").members = vec![member(&key, "Codex", 1)];
    key
}

#[test]
fn an_agents_task_starts_while_any_account_of_the_team_can_change_the_folder() {
    let mut bench = bench();
    let (lead, work) = (bench.lead, bench.work);
    let codex = codex(&mut bench);
    // The account that handed the task out was deleted; Work, of the team, can change it.
    bench.world.accounts.remove(&lead);
    bench.world.teams.get_mut(TEAM).unwrap().accounts = vec![lead, work];
    bench.world.folders = vec![folder(&[lead, work])];
    bench.queued("t0new", "coding", 1);
    assert_eq!(started(&bench.plan()), [("t0new", &codex)]);
    let entry = bench.board.get("t0new").unwrap();
    let team = bench.world.teams.get(TEAM).unwrap();
    assert_eq!(git_account(entry, team, &bench.world), Some(work));
}

#[test]
fn the_goals_lead_makes_the_worktree_first() {
    let mut bench = bench();
    let (lead, work, home) = (bench.lead, bench.work, bench.home);
    codex(&mut bench);
    bench.world.teams.get_mut(TEAM).unwrap().accounts = vec![lead, work];
    bench.world.folders = vec![folder(&[lead, work, home])];
    bench.queued("t0new", "coding", 1);
    bench
        .board
        .get_mut("t0new")
        .unwrap()
        .job
        .place
        .as_mut()
        .unwrap()
        .goal = Some("o00001".into());
    bench.world.goal_leads.insert("o00001".into(), home);
    let entry = bench.board.get("t0new").unwrap();
    let team = bench.world.teams.get(TEAM).unwrap();
    assert_eq!(git_account(entry, team, &bench.world), Some(home));
    // Home only reads it now: the team's 監工 does it.
    let mut reads = folder(&[lead, work, home]);
    reads.read_only = vec![home];
    bench.world.folders = vec![reads];
    let entry = bench.board.get("t0new").unwrap();
    let team = bench.world.teams.get(TEAM).unwrap();
    assert_eq!(git_account(entry, team, &bench.world), Some(lead));
}

#[test]
fn with_no_account_that_can_change_the_folder_the_task_waits_saying_so() {
    let mut bench = bench();
    let lead = bench.lead;
    codex(&mut bench);
    let mut read_only = folder(&[lead]);
    read_only.read_only = vec![lead];
    bench.world.folders = vec![read_only.clone()];
    bench.queued("t0new", "coding", 1);
    assert!(bench.plan().starts.is_empty());
    let waiting = bench.waiting("t0new");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerUnavailable);
    assert_eq!(waiting.worker.unwrap().name, "Codex");
    let note = bench.board.get("t0new").unwrap().note.clone();
    let Some(super::super::super::super::note::Note::NoTeamAccount { agent, folder }) = note else {
        panic!("the task says why: {note:?}");
    };
    assert_eq!(agent, "Codex");
    assert!(folder.contains("repo"), "{folder}");

    // Once the lead may change it, the task starts and the note goes.
    read_only.read_only.clear();
    bench.world.folders = vec![read_only];
    let plan = bench.plan();
    assert_eq!(plan.starts.len(), 1);
}

#[test]
fn the_note_goes_once_the_task_waits_for_something_else() {
    let mut bench = bench();
    let lead = bench.lead;
    codex(&mut bench);
    let mut read_only = folder(&[lead]);
    read_only.read_only = vec![lead];
    bench.world.folders = vec![read_only];
    bench.queued("t0new", "coding", 1);
    bench.plan();
    assert!(bench.board.get("t0new").unwrap().note.is_some());
    // Codex is paused now: that is what it waits for.
    bench.world.held.insert(WorkerKey::Agent("a0001".into()));
    let plan = bench.plan();
    assert!(plan.changed.iter().any(|id| id == "t0new"));
    assert!(bench.board.get("t0new").unwrap().note.is_none());
    assert_eq!(bench.waiting("t0new").rest, Some(TeamRestReason::Held));
}
