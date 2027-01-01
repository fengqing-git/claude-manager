use std::collections::HashMap;

use cm_model::InstanceId;
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::board::record::tests::task;
use crate::crew::schedule::plan::Room;

/// Three tasks of `worker`'s and one of another program of the same account, waiting.
fn state(worker: &TeamMemberRef, other: &TeamMemberRef) -> State {
    let mut state = State::default();
    for (index, worker) in [worker, worker, worker, other].into_iter().enumerate() {
        let mut task = task(&format!("taaaa{index}"));
        task.rank = i64::try_from(index).unwrap();
        task.worker = worker.clone();
        state.tasks.insert(task.id.clone(), task);
    }
    state
}

fn room(worker: &TeamMemberRef, limit: usize, at_work: &[&str]) -> Room {
    let places = Places {
        limit,
        at_work: at_work.iter().map(|host| (*host).to_owned()).collect(),
    };
    Room {
        places: HashMap::from([(worker.clone(), places)]),
        ..Room::default()
    }
}

/// Of the tasks in order, who has a place, and where each other stands in line.
fn line(state: &State, room: &Room) -> Vec<Option<(u32, u32)>> {
    let mut lines = Lines::new(state, &room.places);
    let mut tasks: Vec<&Task> = state.tasks.values().collect();
    tasks.retain(|task| task.state == CrewTaskState::Waiting);
    tasks.sort_by_key(|task| task.rank);
    let mut decisions = Vec::new();
    for task in tasks {
        let wait = lines
            .is_full_for(task)
            .then(|| CrewWait::of(CrewWaitReason::Chats));
        if wait.is_none() {
            lines.took(task);
        }
        decisions.push((task.id.clone(), wait));
    }
    lines.describe(&mut decisions);
    let waits = decisions.into_iter().map(|(_, wait)| wait);
    waits
        .map(|wait| wait.map(|wait| (wait.position.unwrap(), wait.queue.unwrap())))
        .collect()
}

#[test]
fn an_accounts_limit_holds_up_only_whoever_it_is_about() {
    let account = InstanceId::generate();
    let agy = TeamMemberRef::Antigravity(account);
    for other in [
        TeamMemberRef::Account(account),
        TeamMemberRef::Codex(account),
    ] {
        let state = state(&agy, &other);
        let full = Some((1, 1));
        assert_eq!(line(&state, &room(&agy, 2, &[])), [None, None, full, None]);
        let none = room(&agy, 0, &[]);
        let in_line = |place| Some((place, 3));
        assert_eq!(
            line(&state, &none),
            [in_line(1), in_line(2), in_line(3), None]
        );
        assert_eq!(line(&state, &Room::default()), [None; 4], "no limit");
    }
}

#[test]
fn what_else_is_at_work_there_has_its_place_and_a_task_at_work_has_one() {
    let account = InstanceId::generate();
    let agy = TeamMemberRef::Antigravity(account);
    let mut state = state(&agy, &TeamMemberRef::Account(account));
    let hosts = ["the-persons"];
    let full = |place, queue| Some((place, queue));
    assert_eq!(
        line(&state, &room(&agy, 2, &hosts)),
        [None, full(1, 2), full(2, 2), None]
    );
    // One that starts has its place before its conversation is there.
    state.tasks.get_mut("taaaa0").unwrap().state = CrewTaskState::Working;
    assert_eq!(
        line(&state, &room(&agy, 2, &hosts)),
        [full(1, 2), full(2, 2), None]
    );
    assert_eq!(line(&state, &room(&agy, 2, &[])), [None, full(1, 1), None]);
}
