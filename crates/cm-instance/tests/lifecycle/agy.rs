//! The account's agy: installed in the background, tried again after a failure, brought up to
//! date and taken out; and the person's key, settings and sign-in.

use std::time::Duration;

use cm_instance::testing::{AGY_VERSION, EARLIER_AGY_VERSION, FakeAgy, GuestOs};
use cm_instance::{AgyError, AgyInstall, AgyKept, InstanceError, StopMode};
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::fixture::Fixture;

/// More than anything here takes, on a paused clock, which jumps over it.
const LONG: Duration = Duration::from_secs(24 * 60 * 60);
/// More than what waits for nothing takes.
const SOON: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);

/// An account with agy, in a Linux that is as `prepare` leaves it.
async fn with_agy(prepare: impl FnOnce(&mut GuestOs)) -> Fixture {
    let fixture = Fixture::with(|spec| spec.has_antigravity = true);
    prepare(&mut fixture.hypervisor.os.lock().unwrap());
    fixture.ready().await
}

fn in_linux<T>(fixture: &Fixture, look: impl FnOnce(&mut FakeAgy) -> T) -> T {
    look(&mut fixture.hypervisor.os.lock().unwrap().agy)
}

/// agy's scripts so far, by name.
fn scripts(fixture: &Fixture) -> String {
    let os = fixture.hypervisor.os.lock().unwrap();
    os.agy_scripts().join(" ")
}

fn state(fixture: &Fixture) -> AgyInstall {
    fixture.runtime.agy().borrow().clone()
}

fn holds(fixture: &Fixture) -> usize {
    fixture.runtime.activity().borrow().holds
}

fn ready_with(version: &str) -> AgyInstall {
    AgyInstall::Ready {
        version: version.into(),
    }
}

async fn reaches(fixture: &Fixture, wanted: impl Fn(&AgyInstall) -> bool) -> AgyInstall {
    let mut install = fixture.runtime.agy();
    let reached = tokio::time::timeout(LONG, install.wait_for(wanted))
        .await
        .map(|reached| reached.unwrap().clone());
    reached.unwrap_or_else(|_| panic!("stuck at {:?}", *install.borrow()))
}

fn why(error: InstanceError) -> AgyError {
    match error {
        InstanceError::Agy(why) => why,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn it_is_installed_in_the_background_and_then_ready() {
    let fixture = with_agy(|os| os.agy.install_time = 5 * MINUTE).await;
    let downloading =
        |install: &AgyInstall| matches!(install, AgyInstall::Installing { percent: Some(_) });
    reaches(&fixture, downloading).await;
    assert_eq!(holds(&fixture), 1, "Linux does not stop for being idle");
    fixture.runtime.agy_ready().await.unwrap();
    assert_eq!(
        (state(&fixture), holds(&fixture)),
        (ready_with(AGY_VERSION), 0)
    );
    assert_eq!(scripts(&fixture), "files stop install files");

    // Another boot only looks.
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert_eq!(state(&fixture), AgyInstall::Waiting);
    assert!(matches!(
        fixture.runtime.agy_ready().await,
        Err(InstanceError::NotRunning)
    ));
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.runtime.agy_ready().await.unwrap();
    assert_eq!(scripts(&fixture), "files stop install files files");
}

#[tokio::test(start_paused = true)]
async fn an_account_without_it_runs_none_of_it() {
    let fixture = Fixture::new().ready().await;
    tokio::time::sleep(LONG).await;
    assert_eq!(
        (scripts(&fixture).as_str(), state(&fixture)),
        ("", AgyInstall::Waiting)
    );
    let refusal = why(fixture.runtime.agy_ready().await.unwrap_err());
    assert_eq!(
        refusal,
        AgyError::NotInstalled("the account has no agy".into())
    );

    fixture.runtime.want_agy();
    fixture.runtime.agy_ready().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_download_that_breaks_off_goes_on_and_a_failure_is_told_at_once() {
    let fixture = with_agy(|os| {
        os.agy.install_failures = 1;
        os.agy.cut_downloads = 2;
        os.agy.file_failures = 1;
    })
    .await;
    let failed = |install: &AgyInstall| matches!(install, AgyInstall::Failed { detail } if detail.contains("resolve host"));
    reaches(&fixture, failed).await;
    // Whoever needs it now does not wait for the pause to end.
    let asked = Instant::now();
    fixture.runtime.agy_ready().await.unwrap();
    assert!(asked.elapsed() < 5 * MINUTE, "{:?}", asked.elapsed());
    assert_eq!(scripts(&fixture).matches("install").count(), 4);
}

#[tokio::test(start_paused = true)]
async fn without_room_it_is_given_up_until_somebody_asks() {
    let fixture = with_agy(|os| os.agy.is_disk_full = true).await;
    let failed = |install: &AgyInstall| matches!(install, AgyInstall::Failed { .. });
    let AgyInstall::Failed { detail } = reaches(&fixture, failed).await else {
        unreachable!()
    };
    assert_eq!(
        detail,
        "not enough disk space for agy: it needs 700 MB, 300 MB are free"
    );
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), "files stop install");
    let refusal = why(fixture.runtime.agy_ready().await.unwrap_err());
    assert_eq!(refusal, AgyError::NotInstalled(detail));
    in_linux(&fixture, |agy| agy.is_disk_full = false);
    fixture.runtime.agy_ready().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_earlier_release_is_used_until_the_new_one_runs_here() {
    let fixture = with_agy(|os| {
        os.provisioned = true;
        os.agy.installed = Some(EARLIER_AGY_VERSION.into());
        os.agy.is_broken = true;
    })
    .await;
    let asked = Instant::now();
    fixture.runtime.agy_ready().await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    // However often it is tried, nobody hears of it, and Linux may stop meanwhile.
    tokio::time::sleep(LONG).await;
    assert_eq!(
        (state(&fixture), holds(&fixture)),
        (ready_with(EARLIER_AGY_VERSION), 0)
    );
    assert!(scripts(&fixture).matches("install").count() > 6);

    in_linux(&fixture, |agy| agy.is_broken = false);
    reaches(&fixture, |install| *install == ready_with(AGY_VERSION)).await;
    let before = scripts(&fixture);
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), before);
}

#[tokio::test(start_paused = true)]
async fn it_stays_out_until_it_is_wanted_again() {
    let fixture = with_agy(|os| os.agy.install_time = LONG).await;
    reaches(&fixture, |install| {
        matches!(install, AgyInstall::Installing { percent: Some(_) })
    })
    .await;
    let asked = Instant::now();
    fixture.runtime.remove_agy(true).await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    assert_eq!((state(&fixture), holds(&fixture)), (AgyInstall::Waiting, 0));
    tokio::time::sleep(LONG).await;
    assert_eq!(scripts(&fixture), "files stop install stop key remove");

    in_linux(&fixture, |agy| {
        agy.install_time = Duration::ZERO;
        agy.has_records = true;
        agy.is_folder_linked = true;
    });
    fixture.runtime.want_agy();
    fixture.runtime.agy_ready().await.unwrap();
    let refusal = why(fixture.runtime.remove_agy(true).await.unwrap_err());
    assert!(
        matches!(
            refusal,
            AgyError::NotRemoved {
                is_linked: true,
                ..
            }
        ),
        "{refusal:?}"
    );
    in_linux(&fixture, |agy| agy.has_unknown = true);
    let removed = fixture.runtime.remove_agy(false).await.unwrap();
    let aside = "~/.gemini/removed-antigravity-cli";
    assert_eq!(removed.set_aside.as_deref(), Some(aside));
    let removed = fixture.runtime.remove_agy(false).await.unwrap();
    assert_eq!(removed.set_aside, None);
    assert!(in_linux(&fixture, |agy| agy.has_records && agy.installed.is_none()));
    let told: Vec<_> = in_linux(&fixture, |agy| {
        agy.removals
            .iter()
            .map(|told| told["deletes_records"].clone())
            .collect()
    });
    assert_eq!(told, ["yes", "yes", "", ""]);
}

#[tokio::test(start_paused = true)]
async fn a_key_is_kept_used_and_forgotten() {
    let fixture = with_agy(|os| os.agy.settings.extend([("mine".into(), json!(1))])).await;
    let runtime = &fixture.runtime;
    runtime.agy_ready().await.unwrap();
    assert_eq!(runtime.agy_kept().await.unwrap(), AgyKept::Nothing);
    runtime.save_agy_key("made-up-key", None).await.unwrap();
    assert_eq!(
        runtime.agy_kept().await.unwrap(),
        AgyKept::ApiKey { host: None }
    );
    runtime
        .save_agy_key("other-key", Some("https://gateway.example.com/v1beta"))
        .await
        .unwrap();
    let host = Some("gateway.example.com".to_owned());
    assert_eq!(runtime.agy_kept().await.unwrap(), AgyKept::ApiKey { host });
    in_linux(&fixture, |agy| {
        assert_eq!(
            agy.settings,
            map(json!({"mine": 1, "modelProvider": "gemini"}))
        );
        assert_eq!(
            agy.key.as_deref(),
            Some(
                "key=other-key\nbase=https://gateway.example.com\nhost=gateway.example.com\nend\n"
            )
        );
        agy.has_account = true;
    });
    // No script, and so nothing on a command line, has either.
    let has_secrets = {
        let os = fixture.hypervisor.os.lock().unwrap();
        let has_one = |script: &String| script.contains("-key\n") || script.contains("gateway");
        os.scripts.iter().any(has_one)
    };
    assert!(!has_secrets);

    runtime.forget_agy_key().await.unwrap();
    assert_eq!(runtime.agy_kept().await.unwrap(), AgyKept::Google);
    assert_eq!(
        in_linux(&fixture, |agy| agy.settings.clone()),
        map(json!({"mine": 1}))
    );
    runtime.forget_agy_account().await.unwrap();
    assert_eq!(runtime.agy_kept().await.unwrap(), AgyKept::Nothing);
}

#[tokio::test(start_paused = true)]
async fn the_google_project_goes_only_while_it_is_the_one_that_was_there() {
    let fixture = with_agy(|_| {}).await;
    let runtime = &fixture.runtime;
    assert_eq!(runtime.agy_project().await.unwrap(), None);
    let keep = |sum: &str| in_linux(&fixture, |agy| agy.project = Some(sum.to_owned()));
    keep("1 15");
    let was = runtime.agy_project().await.unwrap().unwrap();
    keep("2 15");
    runtime.forget_agy_project(&was).await.unwrap();
    let now = runtime.agy_project().await.unwrap().unwrap();
    assert_ne!(now, was, "somebody else's by now");
    runtime.forget_agy_project(&now).await.unwrap();
    assert_eq!(runtime.agy_project().await.unwrap(), None);
}

/// It takes minutes, and more with a slow network.
#[tokio::test(start_paused = true)]
async fn the_person_signs_in_while_the_program_is_still_on_its_way() {
    let fixture = with_agy(|os| os.agy.install_time = 30 * MINUTE).await;
    reaches(&fixture, |install| {
        matches!(install, AgyInstall::Installing { percent: Some(_) })
    })
    .await;
    let asked = Instant::now();
    let runtime = &fixture.runtime;
    assert_eq!(runtime.agy_kept().await.unwrap(), AgyKept::Nothing);
    runtime.save_agy_key("made-up-key", None).await.unwrap();
    assert_eq!(
        runtime.agy_kept().await.unwrap(),
        AgyKept::ApiKey { host: None }
    );
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    assert!(matches!(state(&fixture), AgyInstall::Installing { .. }));
    runtime.agy_ready().await.unwrap();
}

/// What stays in Linux would be looked after no more.
#[tokio::test(start_paused = true)]
async fn it_is_not_given_up_while_linux_does_not_run() {
    let fixture = with_agy(|_| {}).await;
    fixture.runtime.agy_ready().await.unwrap();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert!(matches!(
        fixture.runtime.remove_agy(false).await,
        Err(InstanceError::NotRunning)
    ));
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.runtime.agy_ready().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn settings_that_agy_cannot_read_are_named() {
    let fixture =
        with_agy(|os| os.agy.broken_settings = Some("line 1, column 3: odd".into())).await;
    let runtime = &fixture.runtime;
    runtime.agy_ready().await.unwrap();
    let broken = AgyError::Settings {
        path: "/home/user/.gemini/antigravity-cli/settings.json".into(),
        problem: "line 1, column 3: odd".into(),
    };
    assert_eq!(why(runtime.check_agy_settings().await.unwrap_err()), broken);
    assert_eq!(
        why(runtime.save_agy_key("made-up-key", None).await.unwrap_err()),
        broken
    );
    assert_eq!(in_linux(&fixture, |agy| agy.key.clone()), None);
    // A key goes in any case.
    in_linux(&fixture, |agy| {
        agy.key = Some("key=made-up-key\nend\n".into())
    });
    assert_eq!(why(runtime.forget_agy_key().await.unwrap_err()), broken);
    assert_eq!(in_linux(&fixture, |agy| agy.key.take()), None);

    in_linux(&fixture, |agy| agy.broken_settings = None);
    runtime.check_agy_settings().await.unwrap();
    let changes = map(json!({"a": [1], "b": null}));
    runtime.change_agy_settings(changes).await.unwrap();
    assert_eq!(
        in_linux(&fixture, |agy| agy.settings.clone()),
        map(json!({"a": [1]}))
    );
}

#[tokio::test(start_paused = true)]
async fn agy_runs_with_the_words_it_is_given() {
    let answer = (1, "Error: not signed in\n".to_owned());
    let fixture = with_agy(|os| {
        os.agy.answers.insert("login --status".into(), answer);
    })
    .await;
    fixture.runtime.agy_ready().await.unwrap();
    let output = fixture
        .runtime
        .run_agy(&["login", "--status"], MINUTE)
        .await
        .unwrap();
    assert_eq!(
        (output.code, output.stdout.as_str()),
        (Some(1), "Error: not signed in\n")
    );
    assert_eq!(
        in_linux(&fixture, |agy| agy.runs.clone()),
        ["login --status"]
    );
}

fn map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("{other}"),
    }
}
