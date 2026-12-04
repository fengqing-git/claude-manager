//! What a phone's switches leave out is refused before anything moves, and kept in the record.

use cm_proto::{RemoteAction, RemoteActivityQuery, RemoteOutcome, method};
use cm_remote::api::{ApiError, PhoneCapability};
use serde_json::json;

use crate::crew_chat::filled;
use crate::setup::Crewed;

fn lacks(error: &ApiError) -> Option<PhoneCapability> {
    match error {
        ApiError::NotAllowed { capability } => Some(*capability),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_without_full_access_sees_everything_and_moves_nothing() {
    let mut crewed = Crewed::start().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();

    let seen = crewed.overview().await;
    assert_eq!(seen["projects"][0]["members"].as_array().unwrap().len(), 3);
    assert_eq!(seen["goals"][0]["id"], goal.as_str());
    let chat = seen["goals"][0]["chat"].clone();
    crewed.call("chat.open", json!({"chat": chat})).await;

    for (method, body) in [
        (
            "crew.startGoal",
            json!({"key": "k", "project": project.id, "text": "More"}),
        ),
        (
            "crew.sendGoal",
            json!({"goal": goal, "key": "k", "text": "PHONE WORDS"}),
        ),
        ("crew.openGoal", json!({"goal": goal})),
        ("crew.landGoal", json!({"goal": goal})),
        ("crew.resumeAll", json!({})),
        ("crew.deleteProject", json!({"project": project.id})),
        (
            "crew.setHandbook",
            json!({"project": project.id, "text": "PHONE WORDS"}),
        ),
        (
            "chat.command",
            json!({"chat": chat, "key": "k", "action": {"kind": "send", "text": "PHONE WORDS"}}),
        ),
    ] {
        let refusal = crewed.refused(method, body).await;
        assert_eq!(
            lacks(&refusal),
            Some(PhoneCapability::FullAccess),
            "{method}: {refusal:?}"
        );
    }

    // The switch to send turned off takes the rest with it.
    crewed.switches(None, None, Some(true)).await;
    crewed.switches(Some(false), None, None).await;
    for (method, body) in [
        ("crew.stopGoal", json!({"goal": goal})),
        ("crew.pauseAll", json!({})),
        (
            "crew.startGoal",
            json!({"key": "k", "project": project.id, "text": "More"}),
        ),
    ] {
        let refusal = crewed.refused(method, body).await;
        assert_eq!(
            lacks(&refusal),
            Some(PhoneCapability::Send),
            "{method}: {refusal:?}"
        );
    }

    assert!(
        filled(&lead.chat)
            .iter()
            .all(|text| !text.contains("PHONE WORDS")),
        "{:?}",
        filled(&lead.chat)
    );
    let now = crewed.overview().await;
    assert_eq!(now["goals"].as_array().unwrap().len(), 1);
    assert_eq!(now["pause"]["isPaused"], false);
    let handbook = crewed
        .call("crew.handbook", json!({"project": project.id}))
        .await;
    assert!(!handbook.to_string().contains("PHONE WORDS"), "{handbook}");

    let activity = crewed
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: crewed.phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let refused = |action: RemoteAction| {
        activity
            .iter()
            .filter(|entry| entry.action == action && entry.outcome == RemoteOutcome::Refused)
            .count()
    };
    for (action, times) in [
        (RemoteAction::CrewStartGoal, 2),
        (RemoteAction::CrewSend, 1),
        (RemoteAction::CrewLand, 1),
        (RemoteAction::CrewResume, 1),
        (RemoteAction::CrewProject, 2),
        (RemoteAction::CrewStop, 1),
        (RemoteAction::CrewPause, 1),
    ] {
        assert_eq!(refused(action), times, "{action:?} of {activity:#?}");
    }
    crewed.assert_kept_to_itself(&[]);
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_or_a_path_the_computer_did_not_name_is_not_taken() {
    let mut crewed = Crewed::with_full_access().await;
    let repo = crewed.whole.repo.to_str().unwrap().to_owned();
    for folder in [repo.as_str(), "p000000000000000000000000", "../.."] {
        let body = json!({"key": folder, "name": "Own", "folders": [folder]});
        let refusal = crewed.refused("crew.createProject", body).await;
        assert!(
            matches!(
                refusal,
                ApiError::NotFound { .. } | ApiError::Invalid { .. }
            ),
            "{folder}: {refusal:?}"
        );
    }
    assert_eq!(crewed.overview().await["projects"], json!([]));
    crewed.whole.stop().await;
}
