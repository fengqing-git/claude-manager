//! `cm-hostctl check`: the permissions the `host` server will have, whether this daemon can
//! still reach the window server at all, and why neither is known when the check keeps failing.

use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_proto::HostCheckProblem;
use serde::Deserialize;

use crate::errors::Chain;

/// Longest wait for one check.
const LIMIT: Duration = Duration::from_secs(5);
/// Failed checks in a row before `host.status` says why; one slow answer is not news.
const REPORTED_AFTER: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Permissions {
    pub(super) screen_recording: Option<bool>,
    pub(super) accessibility: Option<bool>,
}

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Permissions(Permissions),
    /// This daemon outlived the login it started in (the window server restarted and the
    /// person logged in again): the window server turns away whatever it starts, so nothing
    /// can be checked or controlled until it restarts.
    GuiSessionLost,
}

/// `{"guiSession":"lost"}`, or `{"guiSession":"active","screenRecording":…,"accessibility":…}`
/// (a helper from before `guiSession` leaves it out).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Printed {
    gui_session: Option<GuiSession>,
    #[serde(flatten)]
    permissions: Permissions,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum GuiSession {
    Active,
    Lost,
}

impl From<Printed> for Answer {
    fn from(printed: Printed) -> Self {
        match printed.gui_session {
            Some(GuiSession::Lost) => Self::GuiSessionLost,
            Some(GuiSession::Active) | None => Self::Permissions(printed.permissions),
        }
    }
}

/// What `host.status` says about the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Report {
    pub(super) permissions: Option<Permissions>,
    /// Why nothing is known, once checks keep failing.
    pub(super) problem: Option<HostCheckProblem>,
    pub(super) is_gui_session_lost: bool,
}

impl Report {
    fn of(answer: Option<Answer>) -> Self {
        match answer {
            Some(Answer::Permissions(permissions)) => Self {
                permissions: Some(permissions),
                ..Self::default()
            },
            Some(Answer::GuiSessionLost) => Self {
                is_gui_session_lost: true,
                ..Self::default()
            },
            None => Self::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum CheckFailure {
    #[error("could not start the permission check")]
    NotStarted(#[source] std::io::Error),
    #[error("the permission check did not answer within {} seconds", LIMIT.as_secs())]
    TimedOut,
    #[error("could not collect the permission check's answer")]
    Collect(#[source] std::io::Error),
    #[error("the permission check ended ({status}) without a readable answer")]
    Unreadable {
        status: ExitStatus,
        #[source]
        source: serde_json::Error,
    },
}

impl CheckFailure {
    pub(super) fn problem(&self) -> HostCheckProblem {
        match self {
            Self::NotStarted(_) => HostCheckProblem::NotStarted,
            Self::TimedOut => HostCheckProblem::TimedOut,
            Self::Collect(_) | Self::Unreadable { .. } => HostCheckProblem::Unreadable,
        }
    }
}

pub(super) async fn check(program: &Path) -> Result<Answer, CheckFailure> {
    check_within(program, LIMIT).await
}

async fn check_within(program: &Path, limit: Duration) -> Result<Answer, CheckFailure> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("check")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = cm_platform::spawn_child(&mut command).map_err(CheckFailure::NotStarted)?;
    let output = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_elapsed| CheckFailure::TimedOut)?
        .map_err(CheckFailure::Collect)?;
    serde_json::from_slice::<Printed>(&output.stdout)
        .map(Answer::from)
        .map_err(|source| CheckFailure::Unreadable {
            status: output.status,
            source,
        })
}

/// Checks run once per `host.status`, so every few seconds while the page is open; a
/// failure is logged when it starts and when it ends, not each time.
#[derive(Default)]
pub(super) struct Checks {
    state: Mutex<CheckState>,
}

#[derive(Default)]
struct CheckState {
    failures_in_a_row: u32,
    last_answer: Option<Answer>,
}

impl Checks {
    /// The permissions, that this daemon can't reach the window server, or why neither is known
    /// once checks keep failing. A single failed check repeats the last answer, so one slow
    /// moment does not change what the App shows.
    pub(super) async fn run(&self, program: &Path) -> Report {
        self.record(check(program).await)
    }

    fn record(&self, outcome: Result<Answer, CheckFailure>) -> Report {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let failure = match outcome {
            Ok(answer) => {
                if state.failures_in_a_row > 0 {
                    tracing::info!(
                        failed_checks = state.failures_in_a_row,
                        "the permission check answers again"
                    );
                }
                let was_lost = state.last_answer == Some(Answer::GuiSessionLost);
                match answer {
                    Answer::GuiSessionLost if !was_lost => tracing::warn!(
                        "this background service started in an earlier login at the screen and \
                         can no longer reach the window server; restarting it fixes that"
                    ),
                    Answer::Permissions(_) if was_lost => {
                        tracing::info!("the window server answers this background service again");
                    }
                    _ => {}
                }
                *state = CheckState {
                    failures_in_a_row: 0,
                    last_answer: Some(answer),
                };
                return Report::of(Some(answer));
            }
            Err(failure) => failure,
        };
        if state.failures_in_a_row == 0 {
            tracing::warn!(
                problem = ?failure.problem(),
                error = %Chain(&failure),
                "the permission check failed; it is retried with each status request"
            );
        }
        state.failures_in_a_row = state.failures_in_a_row.saturating_add(1);
        if state.failures_in_a_row < REPORTED_AFTER {
            Report::of(state.last_answer)
        } else {
            Report {
                problem: Some(failure.problem()),
                ..Report::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::Arc;

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("cm-hostctl");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// [`check`] of a script that does answer, however long a busy computer takes to run it.
    #[cfg(unix)]
    async fn patient_check(program: &Path) -> Result<Answer, CheckFailure> {
        check_within(program, Duration::from_secs(60)).await
    }

    /// What `work` logs. The subscriber is registered twice: with only one in the program, the
    /// first thread to reach a log line decides for all of them whether anyone wants it, and
    /// other tests' threads have no subscriber.
    fn logged(work: impl FnOnce()) -> String {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = Arc::new(
            tracing_subscriber::fmt()
                .without_time()
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .finish(),
        );
        let _second = tracing::Dispatch::new(Arc::clone(&subscriber));
        tracing::subscriber::with_default(subscriber, work);
        String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reads_the_permissions_the_helper_prints() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = script(
            dir.path(),
            r#"[ "$1" = check ] && printf '{"screenRecording":true,"accessibility":false}\n'"#,
        );
        assert_eq!(
            patient_check(&program).await.unwrap(),
            Answer::Permissions(Permissions {
                screen_recording: Some(true),
                accessibility: Some(false),
            })
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reads_the_structured_answer_including_a_lost_gui_session() {
        let dir = tempfile::TempDir::new().unwrap();
        let active = script(
            dir.path(),
            r#"printf '{"guiSession":"active","screenRecording":false,"accessibility":true}\n'"#,
        );
        assert_eq!(
            patient_check(&active).await.unwrap(),
            Answer::Permissions(Permissions {
                screen_recording: Some(false),
                accessibility: Some(true),
            })
        );
        let lost = script(dir.path(), r#"printf '{"guiSession":"lost"}\n'"#);
        assert_eq!(patient_check(&lost).await.unwrap(), Answer::GuiSessionLost);
        // Windows has neither permission.
        let windows = script(
            dir.path(),
            r#"printf '{"guiSession":"active","screenRecording":null,"accessibility":null}\n'"#,
        );
        assert_eq!(
            patient_check(&windows).await.unwrap(),
            Answer::Permissions(Permissions {
                screen_recording: None,
                accessibility: None,
            })
        );
        let unknown = script(dir.path(), r#"printf '{"guiSession":"elsewhere"}\n'"#);
        assert_eq!(
            patient_check(&unknown).await.unwrap_err().problem(),
            HostCheckProblem::Unreadable
        );
    }

    #[tokio::test]
    async fn a_helper_that_cannot_start_is_not_started() {
        let dir = tempfile::TempDir::new().unwrap();
        let failure = check(&dir.path().join("missing")).await.unwrap_err();
        assert!(
            matches!(failure, CheckFailure::NotStarted(_)),
            "{failure:?}"
        );
        assert_eq!(failure.problem(), HostCheckProblem::NotStarted);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_answer_that_is_not_json_is_unreadable_and_names_the_exit() {
        let dir = tempfile::TempDir::new().unwrap();
        for body in ["echo 'not json'; exit 3", "exit 3"] {
            let failure = patient_check(&script(dir.path(), body)).await.unwrap_err();
            assert_eq!(failure.problem(), HostCheckProblem::Unreadable, "{body}");
            assert!(
                failure.to_string().contains("exit status: 3"),
                "{body}: {failure}"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_helper_that_never_answers_times_out() {
        let dir = tempfile::TempDir::new().unwrap();
        let program = script(dir.path(), "exec sleep 30");
        let started = tokio::time::Instant::now();
        let failure = check(&program).await.unwrap_err();
        assert!(matches!(failure, CheckFailure::TimedOut), "{failure:?}");
        assert!(started.elapsed() >= LIMIT);
        assert_eq!(failure.problem(), HostCheckProblem::TimedOut);
    }

    #[test]
    fn reports_a_failure_once_it_repeats_logs_each_streak_once_and_clears_on_success() {
        let checks = Checks::default();
        let not_started = || CheckFailure::NotStarted(io::Error::from(io::ErrorKind::NotFound));
        let permissions = Permissions {
            screen_recording: Some(true),
            accessibility: Some(false),
        };
        let answer = Answer::Permissions(permissions);
        let answered = Report {
            permissions: Some(permissions),
            ..Report::default()
        };
        let failing = |problem| Report {
            problem: Some(problem),
            ..Report::default()
        };
        let log = logged(|| {
            assert_eq!(
                checks.record(Err(CheckFailure::TimedOut)),
                Report::default()
            );
            assert_eq!(
                checks.record(Err(CheckFailure::TimedOut)),
                failing(HostCheckProblem::TimedOut)
            );
            // The latest reason is the one reported.
            assert_eq!(
                checks.record(Err(not_started())),
                failing(HostCheckProblem::NotStarted)
            );
            for _ in 0..5 {
                assert!(checks.record(Err(CheckFailure::TimedOut)).problem.is_some());
            }
            assert_eq!(checks.record(Ok(answer)), answered);
            assert_eq!(checks.record(Ok(answer)), answered);
            // One failure after an answer repeats it; the second says why instead.
            assert_eq!(checks.record(Err(not_started())), answered);
            assert_eq!(
                checks.record(Err(not_started())),
                failing(HostCheckProblem::NotStarted)
            );
        });
        let warnings: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("the permission check failed"))
            .collect();
        assert_eq!(warnings.len(), 2, "{log}");
        assert!(warnings[0].contains("WARN") && warnings[0].contains("TimedOut"));
        assert!(warnings[1].contains("NotStarted") && warnings[1].contains("entity not found"));
        let recoveries: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("answers again"))
            .collect();
        assert_eq!(recoveries.len(), 1, "{log}");
        assert!(recoveries[0].contains("INFO") && recoveries[0].contains("failed_checks=8"));
    }

    #[test]
    fn a_lost_gui_session_is_reported_at_once_logged_once_and_outlasts_one_failure() {
        let checks = Checks::default();
        let lost = Report {
            is_gui_session_lost: true,
            ..Report::default()
        };
        let log = logged(|| {
            assert_eq!(checks.record(Ok(Answer::GuiSessionLost)), lost);
            assert_eq!(checks.record(Ok(Answer::GuiSessionLost)), lost);
            assert_eq!(checks.record(Err(CheckFailure::TimedOut)), lost);
            assert_eq!(
                checks.record(Err(CheckFailure::TimedOut)).problem,
                Some(HostCheckProblem::TimedOut)
            );
            assert_eq!(checks.record(Ok(Answer::GuiSessionLost)), lost);
        });
        let warnings = log
            .lines()
            .filter(|line| line.contains("earlier login at the screen"))
            .count();
        assert_eq!(warnings, 1, "{log}");
    }
}
