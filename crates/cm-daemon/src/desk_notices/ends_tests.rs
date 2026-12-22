use serde_json::json;

use super::super::samples::{GOAL, at, counts, goal, project};
use super::*;

fn with(counts: serde_json::Value) -> CrewGoal {
    goal(json!({"counts": counts}))
}

#[test]
fn a_goal_ends_once_nothing_of_it_is_open() {
    let mut goals = Goals::default();
    assert!(!goals.see(&with(counts(0, 0, 3))), "it had ended before");
    assert!(!goals.see(&with(counts(0, 1, 3))));
    assert!(!goals.see(&with(counts(1, 0, 3))), "the person is asked");
    assert!(goals.see(&with(counts(0, 0, 4))));
    goals.told(GOAL);
    assert!(!goals.see(&with(counts(0, 0, 4))), "once");
    assert!(!goals.see(&with(counts(0, 1, 4))));
    assert!(
        goals.see(&with(counts(0, 0, 5))),
        "it went on and ended again"
    );
}

#[test]
fn it_is_no_end_while_its_lead_works_or_it_lands() {
    let mut goals = Goals::default();
    goals.see(&with(counts(0, 1, 3)));
    let ended = |change: serde_json::Value| {
        let mut all = json!({"counts": counts(0, 0, 4)});
        all.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        goal(all)
    };
    assert!(!goals.see(&ended(json!({"state": "running"}))));
    let landing = |state: &str| json!({"landing": {"state": state, "into": "main", "ahead": 1}});
    assert!(!goals.see(&ended(landing("landing"))));
    assert!(
        !goals.see(&ended(json!({"counts": counts(0, 0, 0)}))),
        "nothing was done"
    );
    assert!(goals.see(&ended(landing("landed"))));
    assert!(!goals.see(&ended(json!({"isArchived": true}))));
    assert!(
        !goals.see(&ended(json!({}))),
        "put away, it told everything"
    );
}

#[test]
fn landing_with_the_person_s_yes_needs_no_word_after() {
    let mut goals = Goals::default();
    goals.see(&with(counts(0, 1, 3)));
    goals.asked_to_land(GOAL);
    goals.see(&with(counts(1, 0, 4)));
    assert!(!goals.see(&with(counts(0, 0, 4))));
    // More work after it, and it is an end like any other.
    goals.see(&with(counts(0, 1, 4)));
    assert!(goals.see(&with(counts(0, 0, 5))));

    goals.asked_to_land(GOAL);
    goals.see(&with(counts(1, 0, 5)));
    goals.see(&with(counts(0, 1, 5)));
    assert!(
        goals.see(&with(counts(0, 0, 6))),
        "it was not landed but went on"
    );
}

#[test]
fn an_end_says_whose_goal_and_what_was_said() {
    let goal = with(counts(0, 0, 4));
    let notice = finished(&project(), &goal, Some("All done."), at()).notice;
    assert_eq!(
        notice.body,
        DeskNoticeBody::GoalFinished {
            tasks: 4,
            text: Some("All done.".to_owned()),
        }
    );
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert_eq!(notice.stays_secs, Some(8));
    let source = notice.source;
    let lead = source.member.unwrap();
    assert_eq!((lead.name.as_str(), lead.is_lead), ("Pilot", true));
    assert_eq!(lead.card.unwrap().member, "m9a8b7");
    assert_eq!(source.project.as_deref(), Some("Editor"));
    assert_eq!(source.goal.as_deref(), Some("Ship 1.0"));
    assert_eq!(
        notice.answer,
        Some(DeskNoticeAnswer::CrewGoal {
            goal: GOAL.to_owned(),
        })
    );
    let reply = replied(&project(), &goal, None, at());
    assert_eq!(
        reply.notice.body,
        DeskNoticeBody::LeadReplied { text: None }
    );
    assert_eq!(reply.about.session.as_deref(), Some("lead-session"));
    assert_ne!(reply.notice.id, notice.id);
}
