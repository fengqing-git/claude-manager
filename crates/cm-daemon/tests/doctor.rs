//! `system.doctor` against an in-process daemon with a temporary home folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::Language;
use cm_proto::catalog::describe_check;
use cm_proto::method;
use cm_proto::{Check, CheckId, CheckOutcome, CheckStatus, InstallShortcuts};
use common::TestDaemon;

fn find(checks: &[Check], id: CheckId) -> &Check {
    checks.iter().find(|check| check.id == id).unwrap()
}

#[tokio::test]
async fn reports_every_check_once_in_a_stable_order_with_text() {
    let daemon = TestDaemon::start().await;
    std::fs::write(daemon.home().join(".zshrc"), "").unwrap();
    let client = daemon.client().await;
    let checks = client.call::<method::SystemDoctor>(()).await.unwrap();
    let ids: Vec<CheckId> = checks.iter().map(|check| check.id).collect();
    assert_eq!(ids, CheckId::ALL);
    for check in &checks {
        assert!(
            check.id.outcomes().contains(&check.outcome),
            "{} can't be {}",
            check.id,
            check.outcome
        );
        for language in [Language::En, Language::ZhTw] {
            let text = describe_check(check, language);
            assert_ne!(text, check.key(), "{} has no text", check.key());
            assert!(!text.contains('{'), "unfilled placeholder in {text}");
        }
    }
    assert_eq!(find(&checks, CheckId::Daemon).status, CheckStatus::Ok);
    assert_eq!(find(&checks, CheckId::DataDir).status, CheckStatus::Ok);
    assert_eq!(find(&checks, CheckId::Keychain).status, CheckStatus::Ok);
    assert_eq!(
        find(&checks, CheckId::LinuxImage).outcome,
        CheckOutcome::Missing
    );
    let shortcuts = find(&checks, CheckId::Shortcuts);
    assert_eq!(shortcuts.outcome, CheckOutcome::NotInstalled);
    assert_eq!(shortcuts.fix.as_deref(), Some("cm shortcuts install"));
    assert_eq!(
        find(&checks, CheckId::ShortcutsPath).outcome,
        CheckOutcome::NotOnPath
    );

    client
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: None,
            add_to_path: true,
        })
        .await
        .unwrap();
    let checks = client.call::<method::SystemDoctor>(()).await.unwrap();
    assert_eq!(find(&checks, CheckId::Shortcuts).status, CheckStatus::Ok);
    assert_eq!(
        find(&checks, CheckId::ShortcutsPath).status,
        CheckStatus::Ok
    );
    daemon.stop().await;
}
