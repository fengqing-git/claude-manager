use cm_conversations::{Folder, Rules};
use cm_instance::{ConversationLayout, MountProblem};

use super::*;

const APP: &str = "/Users/me/work/app";
const QUICK: Limits = Limits {
    ask: Duration::from_millis(300),
    count: Duration::from_secs(5),
};

fn layout(root: &std::path::Path) -> ConversationLayout {
    let library = root.join("library");
    let project = library.join("-Users-me-work-app");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("a.jsonl"), format!("{{\"cwd\":\"{APP}\"}}\n")).unwrap();
    std::fs::create_dir_all(root.join("private/-tmp-scratch")).unwrap();
    ConversationLayout {
        library,
        private: root.join("private"),
        rules: Rules::new(vec![Folder::new(APP, APP)]),
    }
}

fn asked(is_wanted: bool, is_running: bool, report: Option<ConversationStatus>) -> Asked {
    Asked {
        id: InstanceId::generate(),
        is_wanted,
        is_running,
        report: Box::pin(async move { report }),
    }
}

fn mounted(
    layout: ConversationLayout,
    migration: Option<MigrationReport>,
) -> Option<ConversationStatus> {
    Some(ConversationStatus {
        mount: ConversationMount::Mounted(layout),
        migration,
    })
}

fn failed(kind: MountProblemKind, detail: &str) -> Option<ConversationStatus> {
    Some(ConversationStatus {
        mount: ConversationMount::Failed(MountProblem {
            kind,
            detail: detail.into(),
        }),
        migration: None,
    })
}

#[tokio::test]
async fn each_account_says_whether_it_syncs_and_what_it_sees() {
    let directory = tempfile::tempdir().unwrap();
    let accounts = vec![
        asked(false, true, None),
        asked(true, false, None),
        asked(true, true, mounted(layout(directory.path()), None)),
        asked(
            true,
            true,
            Some(ConversationStatus {
                mount: ConversationMount::Pending,
                migration: None,
            }),
        ),
    ];
    let ids: Vec<InstanceId> = accounts.iter().map(|account| account.id).collect();
    let answers = answer(accounts, &Arc::default(), QUICK).await;
    let ids_answered: Vec<InstanceId> = answers.iter().map(|answer| answer.instance).collect();
    assert_eq!(ids_answered, ids, "every account, in order");
    let states: Vec<_> = answers
        .iter()
        .map(|answer| (answer.state, answer.projects))
        .collect();
    assert_eq!(
        states,
        [
            (ConversationSyncState::Off, None),
            (ConversationSyncState::Stopped, None),
            (ConversationSyncState::Syncing, Some(2)),
            (ConversationSyncState::Syncing, None),
        ]
    );
    assert!(
        answers
            .iter()
            .all(|answer| answer.error.is_none() && answer.problem.is_none())
    );
}

#[tokio::test]
async fn a_view_that_is_not_mounted_says_why() {
    let accounts = vec![
        asked(
            true,
            true,
            failed(
                MountProblemKind::NotMounted,
                "invalid mount result: cm: shared folder conversations is not available",
            ),
        ),
        asked(
            true,
            true,
            failed(
                MountProblemKind::FolderUnavailable,
                "the folder cannot be opened: Permission denied",
            ),
        ),
    ];
    let answers = answer(accounts, &Arc::default(), QUICK).await;
    assert!(
        answers.iter().all(
            |answer| answer.state == ConversationSyncState::Failed && answer.projects.is_none()
        )
    );
    assert_eq!(
        answers[0].problem,
        Some(ConversationSyncProblem::NotMounted)
    );
    let error = answers[0].error.as_deref().unwrap();
    assert!(error.starts_with("The sandbox could not mount the shared conversations"));
    assert!(error.contains("its own conversations for now"));
    assert!(error.ends_with("shared folder conversations is not available"));
    assert_eq!(
        answers[1].problem,
        Some(ConversationSyncProblem::FolderUnavailable)
    );
    assert!(
        answers[1]
            .error
            .as_deref()
            .unwrap()
            .ends_with("Permission denied")
    );
}

#[tokio::test]
async fn a_move_that_did_not_finish_is_told_while_sync_goes_on() {
    let directory = tempfile::tempdir().unwrap();
    let report = |failed, complete, error: Option<&str>| MigrationReport {
        failed,
        diverged: 0,
        complete,
        error: error.map(str::to_owned),
    };
    let accounts = vec![
        asked(
            true,
            true,
            mounted(
                layout(&directory.path().join("a")),
                Some(report(3, false, None)),
            ),
        ),
        asked(
            true,
            true,
            mounted(
                layout(&directory.path().join("b")),
                Some(report(1, false, None)),
            ),
        ),
        asked(
            true,
            true,
            mounted(
                layout(&directory.path().join("c")),
                Some(report(
                    0,
                    false,
                    Some("the disk history and the view are the same folder"),
                )),
            ),
        ),
        asked(
            true,
            true,
            mounted(
                layout(&directory.path().join("d")),
                Some(report(0, true, None)),
            ),
        ),
    ];
    let answers = answer(accounts, &Arc::default(), QUICK).await;
    assert!(
        answers
            .iter()
            .all(|answer| answer.state == ConversationSyncState::Syncing
                && answer.projects == Some(2))
    );
    for answer in &answers[..3] {
        assert_eq!(
            answer.problem,
            Some(ConversationSyncProblem::MigrationIncomplete)
        );
        assert!(
            answer
                .error
                .as_deref()
                .unwrap()
                .ends_with("the next time the sandbox starts.")
        );
    }
    assert!(answers[0].error.as_deref().unwrap().starts_with("3 items"));
    assert!(
        answers[1]
            .error
            .as_deref()
            .unwrap()
            .starts_with("1 item of")
    );
    assert!(answers[2].error.as_deref().unwrap().contains("same folder"));
    assert_eq!(
        (answers[3].problem, answers[3].error.as_deref()),
        (None, None)
    );
}

#[tokio::test]
async fn one_account_that_cannot_answer_does_not_hold_up_the_others() {
    let directory = tempfile::tempdir().unwrap();
    let mut unreadable = layout(&directory.path().join("gone"));
    unreadable.library = unreadable.library.join("missing");
    let silent = Asked {
        id: InstanceId::generate(),
        is_wanted: true,
        is_running: true,
        report: Box::pin(std::future::pending()),
    };
    let accounts = vec![
        silent,
        asked(true, true, mounted(unreadable, None)),
        asked(true, true, None),
        asked(
            true,
            true,
            mounted(layout(&directory.path().join("fine")), None),
        ),
    ];
    let started = std::time::Instant::now();
    let answers = answer(accounts, &Arc::default(), QUICK).await;
    assert!(started.elapsed() < Duration::from_secs(3));
    let states: Vec<_> = answers
        .iter()
        .map(|answer| (answer.state, answer.projects))
        .collect();
    assert_eq!(
        states,
        [
            (ConversationSyncState::Syncing, None),
            (ConversationSyncState::Syncing, None),
            (ConversationSyncState::Syncing, None),
            (ConversationSyncState::Syncing, Some(2)),
        ]
    );
}
