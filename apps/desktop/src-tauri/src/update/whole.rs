//! When a patch does not apply: the daemon drops it and downloads the whole release
//! (`update.withoutPatch`), and the shell waits for that download, which the window shows.

use std::time::Duration;

use cm_proto::{ApiError, ErrorCode, UpdateFile, UpdateState, UpdateStatus, method};

use super::failed;
use crate::link::DaemonLink;

/// How often the shell looks at the download.
const POLL: Duration = Duration::from_millis(500);
/// Longer than a check of the release site may take (the daemon's `CHECK_TIMEOUT`).
const CHECK_WAIT: Duration = Duration::from_secs(40);

/// The daemon calls this needs, so it can be tried without a daemon.
pub(super) trait UpdateCalls {
    async fn without_patch(&self) -> Result<UpdateStatus, ApiError>;
    async fn status(&self) -> Result<UpdateStatus, ApiError>;
    async fn file(&self) -> Result<UpdateFile, ApiError>;
}

impl UpdateCalls for DaemonLink {
    async fn without_patch(&self) -> Result<UpdateStatus, ApiError> {
        self.call_typed::<method::UpdateWithoutPatch>(()).await
    }

    async fn status(&self) -> Result<UpdateStatus, ApiError> {
        self.call_typed::<method::UpdateStatusGet>(()).await
    }

    async fn file(&self) -> Result<UpdateFile, ApiError> {
        self.call_typed::<method::UpdateFileGet>(()).await
    }
}

/// Has the daemon download the whole release instead of the patch, and waits for it.
pub(super) async fn whole_release(calls: &impl UpdateCalls) -> Result<UpdateFile, ApiError> {
    give_up_patch(calls).await?;
    loop {
        tokio::time::sleep(POLL).await;
        let status = calls.status().await?;
        match status.state {
            UpdateState::Downloading { .. } | UpdateState::Checking => {}
            UpdateState::Ready => {
                let file = calls.file().await?;
                return match file.patch_from {
                    None => Ok(file),
                    Some(_) => Err(failed("the whole update did not download")),
                };
            }
            UpdateState::Failed { error } => return Err(error),
            UpdateState::Idle | UpdateState::Available => {
                return Err(failed("the whole update stopped downloading"));
            }
        }
    }
}

/// `update.withoutPatch`. A check of the release site that runs meanwhile holds the ready patch
/// for up to half a minute, which the daemon answers with `not_found`: once the check is over,
/// this asks again, once.
async fn give_up_patch(calls: &impl UpdateCalls) -> Result<(), ApiError> {
    let error = match calls.without_patch().await {
        Ok(_) => return Ok(()),
        Err(error) if error.code == ErrorCode::NotFound => error,
        Err(error) => return Err(error),
    };
    let deadline = tokio::time::Instant::now() + CHECK_WAIT;
    while matches!(calls.status().await?.state, UpdateState::Checking) {
        if tokio::time::Instant::now() >= deadline {
            return Err(error);
        }
        tokio::time::sleep(POLL).await;
    }
    calls.without_patch().await.map(drop)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;

    /// Answers in the order given; `without_patch` and `status` share one script.
    #[derive(Default)]
    struct Script {
        without: Mutex<VecDeque<Result<UpdateStatus, ApiError>>>,
        states: Mutex<VecDeque<UpdateState>>,
        file: Option<UpdateFile>,
        asked: Mutex<Vec<&'static str>>,
    }

    fn status(state: UpdateState) -> UpdateStatus {
        UpdateStatus {
            current: "0.1.55".into(),
            latest: None,
            required: false,
            minimum_version: None,
            state,
            checked_at: None,
        }
    }

    fn whole() -> UpdateFile {
        UpdateFile {
            version: "0.1.56".into(),
            platform: "windows-x64".into(),
            path: r"C:\data\updates\0.1.56\Claude-Manager-0.1.56-windows-x64-setup.exe".into(),
            sha256: "ab".repeat(32),
            patch_from: None,
        }
    }

    fn not_found() -> ApiError {
        ApiError::new(ErrorCode::NotFound, "no patch is ready")
    }

    impl UpdateCalls for Script {
        async fn without_patch(&self) -> Result<UpdateStatus, ApiError> {
            self.asked.lock().unwrap().push("withoutPatch");
            self.without.lock().unwrap().pop_front().unwrap()
        }

        async fn status(&self) -> Result<UpdateStatus, ApiError> {
            self.asked.lock().unwrap().push("status");
            let state = self.states.lock().unwrap().pop_front().unwrap();
            Ok(status(state))
        }

        async fn file(&self) -> Result<UpdateFile, ApiError> {
            self.asked.lock().unwrap().push("file");
            self.file.clone().ok_or_else(not_found)
        }
    }

    fn downloading() -> UpdateState {
        UpdateState::Downloading {
            received: 1,
            total: 2,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_the_whole_release() {
        let script = Script {
            without: Mutex::new([Ok(status(downloading()))].into()),
            states: Mutex::new([downloading(), UpdateState::Ready].into()),
            file: Some(whole()),
            ..Script::default()
        };
        assert_eq!(whole_release(&script).await.unwrap(), whole());
        assert_eq!(
            *script.asked.lock().unwrap(),
            ["withoutPatch", "status", "status", "file"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_running_meanwhile_is_waited_out_and_asked_again_once() {
        let script = Script {
            without: Mutex::new([Err(not_found()), Ok(status(downloading()))].into()),
            states: Mutex::new(
                [
                    UpdateState::Checking,
                    UpdateState::Checking,
                    UpdateState::Ready,
                    UpdateState::Ready,
                ]
                .into(),
            ),
            file: Some(whole()),
            ..Script::default()
        };
        assert_eq!(whole_release(&script).await.unwrap(), whole());
        assert_eq!(
            script.asked.lock().unwrap()[..5],
            ["withoutPatch", "status", "status", "status", "withoutPatch"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_patch_without_a_check_is_a_failure() {
        let script = Script {
            without: Mutex::new([Err(not_found())].into()),
            states: Mutex::new([UpdateState::Ready].into()),
            ..Script::default()
        };
        script.without.lock().unwrap().push_back(Err(not_found()));
        let error = whole_release(&script).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(
            *script.asked.lock().unwrap(),
            ["withoutPatch", "status", "withoutPatch"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_that_never_ends_gives_up() {
        let script = Script {
            without: Mutex::new([Err(not_found())].into()),
            states: Mutex::new(std::iter::repeat_n(UpdateState::Checking, 200).collect()),
            ..Script::default()
        };
        let error = whole_release(&script).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        let asked = script.asked.lock().unwrap();
        assert_eq!(
            asked.iter().filter(|call| **call == "withoutPatch").count(),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_or_stopped_download_ends_the_wait() {
        let failure = failed("disk full");
        let script = Script {
            without: Mutex::new([Ok(status(downloading()))].into()),
            states: Mutex::new(
                [UpdateState::Failed {
                    error: failure.clone(),
                }]
                .into(),
            ),
            ..Script::default()
        };
        assert_eq!(whole_release(&script).await.unwrap_err(), failure);
        let script = Script {
            without: Mutex::new([Ok(status(downloading()))].into()),
            states: Mutex::new([UpdateState::Available].into()),
            ..Script::default()
        };
        assert_eq!(
            whole_release(&script).await.unwrap_err().code,
            ErrorCode::UpdateFailed
        );
    }
}
