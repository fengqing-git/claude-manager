//! A conversation view that cannot be mounted at once: Linux starts without it, it is mounted
//! once that works, and says how moving Linux's own conversations into it goes.

use std::path::PathBuf;
use std::time::Duration;

use cm_instance::testing::HeldFolder;
use cm_instance::{
    ConversationMount, ConversationMove, InstanceEvent, MountProblem, MountProblemKind,
    SessionSharing,
};
use cm_vm::ShareKey;

use crate::fixture::{Fixture, project};

/// Longer than any pause before a view is tried again here.
const LIMIT: Duration = Duration::from_secs(40);
/// What Linux reports once every conversation is in the view.
const DONE: &str = r#"{"copied":2,"joined":1,"failed":0,"waiting":0,"complete":true}"#;

/// An account that has the view from its first boot on.
fn sharing() -> Fixture {
    Fixture::with(|spec| spec.session_sharing = SessionSharing::Conversations(spec.id))
}

/// This computer's conversation folder, as the runtime was given it.
fn library(fixture: &Fixture) -> PathBuf {
    fixture.root.join("mac-home/.claude/projects")
}

fn is_mounted(fixture: &Fixture) -> bool {
    matches!(
        fixture.runtime.conversation_mount(),
        Some(ConversationMount::Mounted(_))
    )
}

fn problem(fixture: &Fixture) -> MountProblem {
    match fixture.runtime.conversation_mount() {
        Some(ConversationMount::Failed(problem)) => problem,
        other => panic!("the view should not be mounted: {other:?}"),
    }
}

/// Waits until the view is mounted and the move into it ended as `outcome`, looking only when an
/// event says that something changed. Answers the warnings until then.
async fn until_moved(fixture: &mut Fixture, outcome: ConversationMove) -> Vec<String> {
    let mut warnings = Vec::new();
    let moved = async {
        loop {
            match fixture.events.recv().await.expect("every event is heard") {
                InstanceEvent::Warning(text) => warnings.push(text),
                InstanceEvent::ConversationsChanged
                    if fixture.runtime.conversation_move() == Some(outcome) =>
                {
                    break;
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(LIMIT, moved)
        .await
        .unwrap_or_else(|_| panic!("the move into the view never ended as {outcome:?}"));
    assert!(is_mounted(fixture));
    warnings
}

/// As on a volume that is not there yet when the computer has just started.
#[tokio::test]
async fn a_folder_that_did_not_answer_during_the_boot_is_mounted_once_it_does() {
    let mut fixture = sharing().created().await;
    fixture.hypervisor.os.lock().unwrap().conversation_report = Some(DONE.into());
    let folder = HeldFolder::stuck(&library(&fixture));
    fixture.runtime.ensure_ready().await.unwrap();
    let found = problem(&fixture);
    assert_eq!(found.kind, MountProblemKind::FolderUnavailable);
    assert!(
        found
            .detail
            .starts_with("this computer's conversation folder"),
        "{found:?}"
    );
    assert!(!found.detail.contains('/'), "it says no path: {found:?}");
    assert_eq!(fixture.runtime.conversation_move(), None);

    // It is asked about every 5 s, and still only one look waits there.
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert_eq!(folder.looks(), 1);
    assert_eq!(problem(&fixture), found);

    folder.release();
    let warnings = until_moved(&mut fixture, ConversationMove::Done).await;
    assert_eq!(fixture.hypervisor.launches(), 1, "without a restart");
    let refusals = warnings.iter().filter(|text| text.contains("not shared"));
    assert_eq!(refusals.count(), 1, "{warnings:?}");
}

/// As while conversations in use are still being copied into the view.
#[tokio::test]
async fn a_view_that_linux_did_not_mount_is_tried_again() {
    let mut fixture = sharing().created().await;
    {
        let mut os = fixture.hypervisor.os.lock().unwrap();
        os.mount_failures = 2;
        os.conversation_report = Some(DONE.into());
    }
    fixture.runtime.ensure_ready().await.unwrap();
    let found = problem(&fixture);
    assert_eq!(found.kind, MountProblemKind::NotMounted);
    assert!(found.detail.contains("still being copied"), "{found:?}");

    let warnings = until_moved(&mut fixture, ConversationMove::Done).await;
    assert_eq!(fixture.hypervisor.os.lock().unwrap().mount_failures, 0);
    let failures = warnings
        .iter()
        .filter(|text| text.contains("not fully mounted"));
    assert_eq!(failures.count(), 1, "said once: {warnings:?}");
}

#[tokio::test]
async fn a_folder_slower_than_an_update_waits_is_mounted_all_the_same() {
    let mut fixture = Fixture::new().ready().await;
    fixture.hypervisor.os.lock().unwrap().conversation_report = Some(DONE.into());
    let folder = HeldFolder::slow(&library(&fixture), Duration::from_secs(6));
    let sharing = SessionSharing::Conversations(fixture.runtime.id());
    fixture.runtime.set_session_sharing(sharing).await.unwrap();
    assert_eq!(problem(&fixture).kind, MountProblemKind::FolderUnavailable);

    until_moved(&mut fixture, ConversationMove::Done).await;
    assert_eq!(folder.looks(), 1, "the answer that came late is taken");
}

#[tokio::test]
async fn a_folder_that_can_be_used_again_is_mounted_by_itself() {
    let mut fixture = Fixture::new().ready().await;
    fixture.hypervisor.os.lock().unwrap().conversation_report = Some(DONE.into());
    // A file where the account's own conversations go.
    let own = fixture.instance_dir().join("conversations");
    std::fs::write(&own, "").unwrap();
    let sharing = SessionSharing::Conversations(fixture.runtime.id());
    fixture.runtime.set_session_sharing(sharing).await.unwrap();
    let found = problem(&fixture);
    assert_eq!(found.kind, MountProblemKind::FolderUnavailable);
    assert!(
        found
            .detail
            .starts_with("the account's own conversation folder"),
        "{found:?}"
    );

    std::fs::remove_file(&own).unwrap();
    until_moved(&mut fixture, ConversationMove::Done).await;
}

/// Without the view, a Claude Code that runs would write to Linux's own disk again.
#[tokio::test]
async fn a_mounted_view_stays_while_its_folder_is_slow_to_answer() {
    let mut fixture = Fixture::new().ready().await;
    fixture.hypervisor.os.lock().unwrap().conversation_report = Some(DONE.into());
    let sharing = SessionSharing::Conversations(fixture.runtime.id());
    fixture.runtime.set_session_sharing(sharing).await.unwrap();
    until_moved(&mut fixture, ConversationMove::Done).await;

    // Mounted anew, the view would have conversations on their way again.
    fixture.hypervisor.os.lock().unwrap().is_move_held = true;
    let vm = fixture.hypervisor.last_vm();
    let earlier = vm.share_sets.lock().unwrap().len();
    let app = fixture.root.join("app");
    std::fs::create_dir(&app).unwrap();
    let slow = HeldFolder::slow(&library(&fixture), Duration::from_secs(6));
    let projects = vec![project(&app, false)];
    fixture.runtime.set_projects(projects).await.unwrap();
    assert_eq!(slow.looks(), 1);
    assert!(is_mounted(&fixture));
    let done = Some(ConversationMove::Done);
    assert_eq!(fixture.runtime.conversation_move(), done);

    let key = ShareKey::new("conversations").unwrap();
    let sets = vm.share_sets.lock().unwrap();
    assert!(sets.len() > earlier);
    assert!(sets[earlier..].iter().all(|set| set.0.contains_key(&key)));
    let share = &sets.last().unwrap().0[&key];
    let view = share.conversations.as_ref().expect("a conversation view");
    assert_eq!(view.library, library(&fixture));
    let folders: Vec<&str> = view
        .rules
        .folders
        .iter()
        .map(|folder| folder.host_path.as_str())
        .collect();
    assert_eq!(folders, [app.to_str().unwrap()]);
}

#[tokio::test]
async fn the_move_into_the_view_is_followed_to_its_end() {
    let mut fixture = Fixture::new().ready().await;
    let sharing = SessionSharing::Conversations(fixture.runtime.id());
    assert_eq!(fixture.runtime.conversation_move(), None);
    fixture.hypervisor.os.lock().unwrap().is_move_held = true;
    fixture.runtime.set_session_sharing(sharing).await.unwrap();
    assert!(is_mounted(&fixture));
    let moving = Some(ConversationMove::Moving);
    assert_eq!(fixture.runtime.conversation_move(), moving);

    // An update that finds the view mounted changes nothing about the move.
    fixture.runtime.set_projects(Vec::new()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fixture.runtime.conversation_move(), moving);

    {
        let mut os = fixture.hypervisor.os.lock().unwrap();
        os.conversation_report = Some(r#"{"copied":1,"failed":1,"waiting":1}"#.into());
        os.is_move_held = false;
    }
    until_moved(&mut fixture, ConversationMove::Unfinished).await;

    for (report, outcome) in [
        (None, ConversationMove::Unknown),
        (Some(DONE), ConversationMove::Done),
    ] {
        let runtime = &fixture.runtime;
        runtime
            .set_session_sharing(SessionSharing::Off)
            .await
            .unwrap();
        assert_eq!(runtime.conversation_mount(), Some(ConversationMount::Off));
        assert_eq!(runtime.conversation_move(), None);

        fixture.hypervisor.os.lock().unwrap().conversation_report = report.map(str::to_owned);
        runtime.set_session_sharing(sharing).await.unwrap();
        until_moved(&mut fixture, outcome).await;
    }
}
