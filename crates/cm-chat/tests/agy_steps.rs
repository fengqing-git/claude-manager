//! The model's list of what it has to do, as the desktop's panel has it.

mod agy_support;

use agy_support::{Player, Sample, Talk};
use cm_chat_proto::desktop::DesktopPlanStatus::{
    self, Completed, Failed, InProgress, Pending, Skipped,
};
use pretty_assertions::assert_eq;
use serde_json::json;

fn list_of(talk: &Talk) -> Vec<(String, DesktopPlanStatus)> {
    let plan = talk.engine.chat_desktop().plan.into_iter();
    plan.map(|step| (step.content, step.status)).collect()
}

fn official() -> Vec<(String, DesktopPlanStatus)> {
    let steps = [
        ("Step done", Completed),
        ("Step failed", Failed),
        ("Step skipped", Skipped),
        ("Step in_progress", InProgress),
        ("Step pending", Pending),
    ];
    steps
        .map(|(title, status)| (title.to_owned(), status))
        .to_vec()
}

/// Its second call has a word that `agy` does not know, and failed.
#[test]
fn the_official_list() {
    let mut first = Player::new(Sample::read("steps").of("a")).play();
    assert_eq!(list_of(&first), official());
    let picture = first.picture();
    assert_eq!(
        picture[..3],
        ["> message 1", "said ok", "end done 30"],
        "the panel shows it, and no row"
    );
    let next = Player::on(Sample::read("steps").of("b"), first.taken_up()).play();
    assert_eq!(list_of(&next), official(), "as it was left");
}

#[test]
fn each_call_has_the_whole_list() {
    let mut talk = Talk::started();
    talk.send("Do it.").expect("taken");
    let mut call = |number: u32, steps: &serde_json::Value, status: &str| {
        let id = format!("call-{number}");
        talk.call(
            &id,
            "update_steps",
            &json!({ "steps": steps }),
            "in_progress",
        );
        talk.call(&id, "update_steps", &json!({ "steps": steps }), status);
        list_of(&talk)
    };
    let two =
        json!([{ "title": "a", "status": "in_progress" }, { "title": "b", "status": "pending" }]);
    assert_eq!(call(1, &two, "completed").len(), 2);
    let one = json!([{ "title": "b", "status": "done" }]);
    assert_eq!(call(2, &one, "failed").len(), 2, "it was not taken");
    assert_eq!(call(3, &one, "completed"), [("b".to_owned(), Completed)]);
    assert_eq!(call(4, &json!([]), "completed"), []);
}
