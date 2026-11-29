use std::io;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::{Result, Scenario, run};

#[derive(Default)]
struct State {
    grants: [bool; 3],
    live: [bool; 2],
    launch_calls: [usize; 2],
    revoke_calls: [usize; 3],
    close_calls: [usize; 2],
}

#[derive(Default)]
struct Faults {
    second_launch_fails: bool,
    exercise_panics: bool,
    revoke_fails: Option<usize>,
    revoke_hangs: Option<usize>,
    close_fails: Option<usize>,
    close_panics: Option<usize>,
    close_hangs: Option<usize>,
}

#[derive(Default)]
struct Fixture {
    state: Arc<Mutex<State>>,
    faults: Arc<Faults>,
}

struct Participant {
    index: usize,
    state: Arc<Mutex<State>>,
    faults: Arc<Faults>,
}

#[async_trait::async_trait(?Send)]
impl Scenario for Fixture {
    type Participant = Participant;

    async fn launch(&mut self, index: usize) -> Result<Participant> {
        self.state.lock().unwrap().launch_calls[index] += 1;
        if index == 0 {
            self.state.lock().unwrap().grants[0] = true;
        } else if self.faults.second_launch_fails {
            return Err(io::Error::other("injected second launch failure").into());
        }
        self.state.lock().unwrap().live[index] = true;
        Ok(Participant {
            index,
            state: Arc::clone(&self.state),
            faults: Arc::clone(&self.faults),
        })
    }

    async fn exercise(&mut self, _: &mut [Participant]) -> Result<Value> {
        self.state.lock().unwrap().grants.fill(true);
        assert!(!self.faults.exercise_panics, "injected exercise panic");
        Ok(json!({"owned_fixture_exercised":true}))
    }

    async fn revoke(&mut self, index: usize) -> Result<()> {
        self.state.lock().unwrap().revoke_calls[index] += 1;
        if self.faults.revoke_hangs == Some(index) {
            return std::future::pending().await;
        }
        if self.faults.revoke_fails == Some(index) {
            return Err(io::Error::other("injected permission removal failure").into());
        }
        self.state.lock().unwrap().grants[index] = false;
        Ok(())
    }

    async fn close(participant: &mut Participant) -> Result<()> {
        let index = participant.index;
        participant.state.lock().unwrap().close_calls[index] += 1;
        assert_ne!(
            participant.faults.close_panics,
            Some(index),
            "injected close panic"
        );
        if participant.faults.close_hangs == Some(index) {
            return std::future::pending().await;
        }
        if participant.faults.close_fails == Some(index) {
            return Err(io::Error::other("injected browser close failure").into());
        }
        participant.state.lock().unwrap().live[index] = false;
        Ok(())
    }

    fn observe(&self) -> Value {
        let state = self.state.lock().unwrap();
        json!({"grants":state.grants,"live":state.live})
    }
}

fn fixture(faults: Faults) -> Fixture {
    Fixture {
        faults: Arc::new(faults),
        ..Fixture::default()
    }
}

#[tokio::test]
async fn second_launch_failure_revokes_grants_and_closes_the_first_participant() {
    let mut fixture = fixture(Faults {
        second_launch_fails: true,
        ..Faults::default()
    });
    let report = run(&mut fixture).await;
    let state = fixture.state.lock().unwrap();
    assert!(!report.passed);
    assert!(report.failure.as_ref().unwrap().contains("second launch"));
    assert_eq!(state.revoke_calls, [1, 1, 1]);
    assert_eq!(state.close_calls, [1, 0]);
    assert_eq!(state.grants, [false; 3]);
    assert_eq!(state.live, [false; 2]);
    assert!(report.closes[0].passed);
    assert!(!report.closes[1].attempted);
    assert!(!report.closes[1].passed);
    let saved = serde_json::to_value(&report).unwrap();
    assert_eq!(saved["launches"][1]["passed"], false);
    assert_eq!(saved["closes"][0]["passed"], true);
    assert_eq!(saved["passed"], false);
}

#[tokio::test]
async fn second_launch_error_does_not_hide_failure_to_close_the_first_participant() {
    let mut fixture = fixture(Faults {
        second_launch_fails: true,
        close_fails: Some(0),
        ..Faults::default()
    });
    let report = run(&mut fixture).await;
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.revoke_calls, [1, 1, 1]);
    assert_eq!(state.close_calls, [1, 0]);
    assert!(!report.closes[0].passed);
    let failure = report.result().unwrap_err().to_string();
    assert!(failure.contains("second launch failure"));
    assert!(failure.contains("browser close failure"));
    assert!(!report.passed);
}

#[tokio::test]
async fn exercise_panic_still_revokes_all_grants_and_closes_both_participants() {
    let mut fixture = fixture(Faults {
        exercise_panics: true,
        ..Faults::default()
    });
    let report = run(&mut fixture).await;
    let state = fixture.state.lock().unwrap();
    assert!(!report.passed);
    assert!(report.failure.as_ref().unwrap().contains("panicked"));
    assert_eq!(report.exercise, None);
    assert_eq!(state.revoke_calls, [1, 1, 1]);
    assert_eq!(state.close_calls, [1, 1]);
    assert_eq!(state.grants, [false; 3]);
    assert_eq!(state.live, [false; 2]);
    assert!(report.revocations.iter().all(|step| step.passed));
    assert!(report.closes.iter().all(|step| step.passed));
    assert!(report.result().is_err());
}

#[tokio::test]
async fn cleanup_errors_and_panics_are_preserved_without_skipping_other_resources() {
    let mut fixture = fixture(Faults {
        revoke_fails: Some(0),
        close_fails: Some(0),
        close_panics: Some(1),
        ..Faults::default()
    });
    let report = run(&mut fixture).await;
    let state = fixture.state.lock().unwrap();
    assert!(!report.passed);
    assert_eq!(state.revoke_calls, [1, 1, 1]);
    assert_eq!(state.close_calls, [1, 1]);
    assert!(!report.revocations[0].passed);
    assert!(report.revocations[1..].iter().all(|step| step.passed));
    let failure = report.result().unwrap_err().to_string();
    assert!(failure.contains("permission removal failure"));
    assert!(failure.contains("browser close failure"));
    assert!(failure.contains("panicked"));
}

#[tokio::test(start_paused = true)]
async fn bounded_cleanup_timeouts_are_failures_and_other_cleanup_still_runs() {
    let mut fixture = fixture(Faults {
        revoke_hangs: Some(0),
        close_hangs: Some(0),
        ..Faults::default()
    });
    let report = run(&mut fixture).await;
    let state = fixture.state.lock().unwrap();
    assert!(!report.passed);
    assert_eq!(state.revoke_calls, [1, 1, 1]);
    assert_eq!(state.close_calls, [1, 1]);
    assert!(!report.revocations[0].passed);
    assert!(!report.closes[0].passed);
    assert!(report.closes[1].passed);
    assert!(report.result().unwrap_err().to_string().contains("elapsed"));
}

#[tokio::test]
async fn successful_exercise_requires_all_launches_revocations_and_closes_to_pass() {
    let mut fixture = Fixture::default();
    let report = run(&mut fixture).await;
    assert!(report.passed);
    assert!(report.result().is_ok());
    assert!(
        report
            .launches
            .iter()
            .all(|step| step.attempted && step.passed)
    );
    assert!(
        report
            .revocations
            .iter()
            .all(|step| step.attempted && step.passed)
    );
    assert!(
        report
            .closes
            .iter()
            .all(|step| step.attempted && step.passed)
    );
    assert_eq!(report.before_cleanup["grants"], json!([true, true, true]));
    assert_eq!(report.after_cleanup["grants"], json!([false, false, false]));
    assert_eq!(report.after_cleanup["live"], json!([false, false]));
}
