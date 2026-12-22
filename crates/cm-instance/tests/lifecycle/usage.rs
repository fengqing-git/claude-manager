//! Sessions, resume, the signed-in account, time zone and locale.

use std::time::Duration;

use cm_instance::{ExitStatus, InstanceError, InstanceEvent, SessionCommand, StopMode};

use crate::fixture::{Fixture, collect};

#[tokio::test]
async fn sessions_count_as_activity_and_publish_login_links() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let mut fixture = fixture.ready().await;
    let session = fixture
        .session(
            SessionCommand::Exec(vec!["osc".into(), "https://claude.ai/oauth?state=1".into()]),
            true,
        )
        .await;
    assert_eq!(fixture.runtime.activity().borrow().sessions, 1);
    let id = session.id();
    let (output, urls, status) = collect(session).await;
    assert_eq!(output, b"beforeafter");
    assert_eq!(urls[0].as_str(), "https://claude.ai/oauth?state=1");
    assert_eq!(status, ExitStatus::Code(0));
    assert_eq!(fixture.runtime.activity().borrow().sessions, 0);
    let published = fixture
        .drain_events()
        .into_iter()
        .find_map(|event| match event {
            InstanceEvent::OpenUrl { session, url } => Some((session, url)),
            _ => None,
        });
    assert_eq!(published, Some((id, urls[0].clone())));

    let (_, _, status) = collect(
        fixture
            .session(
                SessionCommand::Exec(vec!["fail".into(), "42".into()]),
                false,
            )
            .await,
    )
    .await;
    assert_eq!(status, ExitStatus::Code(42));
}

#[tokio::test]
async fn host_resume_pushes_the_clock() {
    let mut fixture = Fixture::ready(Fixture::new()).await;
    let vm = fixture.hypervisor.last_vm();
    let before = vm.os.lock().unwrap().count("date -u -s @");
    fixture
        .runtime
        .host_resumed(Duration::from_secs(3600))
        .await;
    assert_eq!(vm.os.lock().unwrap().count("date -u -s @"), before + 1);
    assert!(
        fixture
            .drain_events()
            .contains(&InstanceEvent::HostResumed {
                slept: Duration::from_secs(3600)
            })
    );
}

#[tokio::test]
async fn reads_the_signed_in_account_from_linux() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    assert_eq!(fixture.runtime.signed_in_account().await.unwrap(), None);
    fixture.hypervisor.os.lock().unwrap().signed_in_email = Some("someone@example.com".into());
    let signed_in = fixture.runtime.signed_in_account().await.unwrap().unwrap();
    assert_eq!(signed_in.email, "someone@example.com");
    assert!(signed_in.plan.is_empty());
    fixture.hypervisor.os.lock().unwrap().signed_in_plan = serde_json::json!({
        "planDisplayName": "Team",
        "seatTier": "team_premium",
        "userRateLimitTier": "default_claude_max_5x",
    })
    .as_object()
    .unwrap()
    .clone();
    let signed_in = fixture.runtime.signed_in_account().await.unwrap().unwrap();
    assert_eq!(
        signed_in.plan,
        cm_instance::ClaudePlan {
            name: Some("Team".into()),
            seat_tier: Some("team_premium".into()),
            billing_type: None,
            rate_tier: Some("default_claude_max_5x".into()),
        }
    );
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert!(matches!(
        fixture.runtime.signed_in_account().await,
        Err(InstanceError::NotRunning)
    ));
}

#[tokio::test]
async fn the_environment_is_applied_live_and_at_the_next_boot() {
    let fixture = Fixture::new().ready().await;
    // The first boot set the account's settings (the fixture's UTC and C.UTF-8).
    assert_eq!(
        fixture.hypervisor.os.lock().unwrap().environment,
        Some(("UTC".to_owned(), "C.UTF-8".to_owned()))
    );
    fixture
        .runtime
        .set_environment("Asia/Taipei", "zh_TW.UTF-8")
        .await
        .unwrap();
    assert_eq!(
        fixture.hypervisor.os.lock().unwrap().environment,
        Some(("Asia/Taipei".to_owned(), "zh_TW.UTF-8".to_owned()))
    );

    // Refused before Linux hears of it.
    let scripts = fixture.hypervisor.os.lock().unwrap().scripts.len();
    assert!(matches!(
        fixture
            .runtime
            .set_environment("../../etc/shadow", "C.UTF-8")
            .await,
        Err(InstanceError::InvalidTimezone(_))
    ));
    assert!(matches!(
        fixture
            .runtime
            .set_environment("UTC", "en_US.UTF-8; reboot")
            .await,
        Err(InstanceError::InvalidLocale(_))
    ));
    assert_eq!(fixture.hypervisor.os.lock().unwrap().scripts.len(), scripts);
    // Names Linux does not know come back as the same errors.
    fixture.hypervisor.os.lock().unwrap().environment_exit = 4;
    assert!(matches!(
        fixture.runtime.set_environment("UTC", "xx_YY.UTF-8").await,
        Err(InstanceError::InvalidLocale(locale)) if locale == "xx_YY.UTF-8"
    ));
    fixture.hypervisor.os.lock().unwrap().environment_exit = 0;

    // While stopped, the change waits for the next boot.
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    fixture
        .runtime
        .set_environment("Europe/Berlin", "de_DE.UTF-8")
        .await
        .unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(
        fixture.hypervisor.os.lock().unwrap().environment,
        Some(("Europe/Berlin".to_owned(), "de_DE.UTF-8".to_owned()))
    );
}

#[tokio::test]
async fn a_time_zone_that_linux_did_not_take_is_known() {
    let fixture = Fixture::new().ready().await;
    let (runtime, os) = (&fixture.runtime, &fixture.hypervisor.os);
    assert!(runtime.has_timezone());

    // Only the locale failed.
    os.lock().unwrap().environment_exit = 4;
    let refused = runtime.set_environment("Asia/Taipei", "xx_YY.UTF-8").await;
    assert!(matches!(refused, Err(InstanceError::InvalidLocale(_))));
    assert!(runtime.has_timezone());
    os.lock().unwrap().environment_exit = 3;
    let refused = runtime.set_environment("Asia/Saigon", "C.UTF-8").await;
    assert!(matches!(refused, Err(InstanceError::InvalidTimezone(_))));
    assert!(!runtime.has_timezone());
    os.lock().unwrap().environment_exit = 0;

    // The boot goes on without it, and it can be given again.
    runtime.stop(StopMode::Force).await.unwrap();
    assert!(!runtime.has_timezone());
    let berlin = ("Europe/Berlin", "de_DE.UTF-8");
    runtime.set_environment(berlin.0, berlin.1).await.unwrap();
    os.lock().unwrap().timezone_failures = 2;
    runtime.ensure_ready().await.unwrap();
    assert!(!runtime.has_timezone());
    let failed = runtime.set_environment(berlin.0, berlin.1).await;
    assert!(matches!(failed, Err(InstanceError::GuestCommand { .. })));
    assert!(!runtime.has_timezone());
    runtime.set_environment(berlin.0, berlin.1).await.unwrap();
    assert!(runtime.has_timezone());
}
