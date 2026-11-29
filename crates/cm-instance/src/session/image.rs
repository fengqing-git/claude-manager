//! Images belong to the exact SSH connection and terminal that accepted the paste.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{GuestClient, RunOpts, SessionInput};
use serde::Deserialize;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::error::{InstanceError, Result};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SESSION_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMAGES: usize = 16;
const SCRIPT: &str = include_str!("paste_image.py");
static UPLOADS: Semaphore = Semaphore::const_new(4);

#[derive(Clone)]
pub struct SessionImageInput(Arc<Images>);

struct Images {
    client: GuestClient,
    input: SessionInput,
    token: String,
    ended: CancellationToken,
    cleaning: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    created: bool,
    bytes: usize,
    count: usize,
}

impl State {
    fn accepts(&self, bytes: usize) -> bool {
        bytes <= MAX_BYTES
            && self.count < MAX_IMAGES
            && self.bytes.saturating_add(bytes) <= MAX_SESSION_BYTES
    }

    fn reserve(&mut self, bytes: usize) -> bool {
        if !self.accepts(bytes) {
            return false;
        }
        // A timed-out transfer can create a file without returning its path.
        self.bytes += bytes;
        self.count += 1;
        true
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Uploaded {
    path: String,
}

impl SessionImageInput {
    pub(super) fn new(client: GuestClient, input: SessionInput) -> Self {
        Self(Arc::new(Images {
            client,
            input,
            token: uuid::Uuid::new_v4().simple().to_string(),
            ended: CancellationToken::new(),
            cleaning: AtomicBool::new(false),
            state: Mutex::new(State::default()),
        }))
    }

    /// Saves a validated PNG and pastes only its generated path, without submitting input.
    pub async fn paste(&self, png: Bytes) -> Result<()> {
        let permit = UPLOADS.try_acquire().map_err(|_| failed())?;
        let images = self.clone();
        // An aborted terminal writer must not interrupt upload before its cleanup can run.
        tokio::spawn(async move {
            let _permit = permit;
            images.upload(png).await
        })
        .await
        .map_err(InstanceError::join("pasting a terminal image"))?
    }

    async fn upload(&self, png: Bytes) -> Result<()> {
        let mut state = self.0.state.lock().await;
        if self.0.ended.is_cancelled() {
            return Err(InstanceError::ImagePasteEnded);
        }
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(failed());
        }
        if !state.reserve(png.len()) {
            return Err(InstanceError::ImagePasteLimit);
        }
        let header = format!(
            "{{\"session\":\"{}\",\"create\":{}}}\n",
            self.0.token, !state.created
        );
        let mut data = Vec::with_capacity(header.len() + png.len());
        data.extend_from_slice(header.as_bytes());
        data.extend_from_slice(&png);
        state.created = true;
        // Even if the terminal ends meanwhile, finish this bounded transfer before cleanup.
        let output = self
            .0
            .client
            .run_with_input(&command("save"), Bytes::from(data), options())
            .await?;
        if !output.status.is_success() || output.truncated {
            return Err(failed());
        }
        let uploaded: Uploaded = serde_json::from_slice(&output.stdout).map_err(|_| failed())?;
        let prefix = format!("/tmp/cm-paste-{}/", self.0.token);
        if !valid_path(&uploaded.path, &prefix) {
            return Err(failed());
        }
        if self.0.ended.is_cancelled() {
            return Err(InstanceError::ImagePasteEnded);
        }
        self.0
            .input
            .write(Bytes::from(format!("\x1b[200~{}\x1b[201~ ", uploaded.path)))
            .await?;
        Ok(())
    }

    pub(super) fn end(&self) {
        self.0.ended.cancel();
        if self.0.cleaning.swap(true, Ordering::AcqRel) {
            return;
        }
        let images = self.clone();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            let state = images.0.state.lock().await;
            // Files stay available until the exact owning CLI session has ended.
            if state.created {
                let result = images
                    .0
                    .client
                    .run_with_input(
                        &command("clean"),
                        Bytes::copy_from_slice(images.0.token.as_bytes()),
                        options(),
                    )
                    .await;
                if !matches!(result, Ok(output) if output.status.is_success()) {
                    tracing::warn!("could not remove a closed terminal's pasted images");
                }
            }
        });
    }
}

fn valid_path(path: &str, prefix: &str) -> bool {
    let Some(name) = path
        .strip_prefix(prefix)
        .and_then(|name| name.strip_suffix(".png"))
    else {
        return false;
    };
    name.len() == 32
        && name
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn command(operation: &str) -> String {
    format!("python3 -c {} {operation}", cm_guest::quote(SCRIPT))
}

fn options() -> RunOpts {
    RunOpts {
        timeout: Duration::from_secs(20),
        max_output: 512,
        ..RunOpts::default()
    }
}

fn failed() -> InstanceError {
    InstanceError::GuestCommand {
        action: "pasting an image",
        detail: "the image could not be attached to this terminal".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_individual_and_cumulative_uploads_without_overflow() {
        assert!(State::default().accepts(MAX_BYTES));
        assert!(!State::default().accepts(MAX_BYTES + 1));
        assert!(
            !State {
                count: MAX_IMAGES,
                ..State::default()
            }
            .accepts(1)
        );
        assert!(
            !State {
                bytes: MAX_SESSION_BYTES,
                ..State::default()
            }
            .accepts(1)
        );
        assert!(
            !State {
                bytes: usize::MAX,
                ..State::default()
            }
            .accepts(1)
        );
    }

    #[test]
    fn guest_cannot_supply_terminal_controls_or_another_sessions_path() {
        let prefix = "/tmp/cm-paste-0123456789abcdef0123456789abcdef/";
        assert!(valid_path(
            &format!("{prefix}{}.png", "a".repeat(32)),
            prefix
        ));
        for path in [
            "/tmp/elsewhere.png",
            "/tmp/cm-paste-0123456789abcdef0123456789abcdef/../escape.png",
            "/tmp/cm-paste-0123456789abcdef0123456789abcdef/\x1b[201~.png",
            "/tmp/cm-paste-0123456789abcdef0123456789abcdef/$(echo injected).png",
        ] {
            assert!(!valid_path(path, prefix));
        }
    }

    #[test]
    fn reservations_are_bounded_without_a_completed_paste() {
        let mut state = State::default();
        for _ in 0..MAX_IMAGES {
            assert!(state.reserve(1));
        }
        assert!(!state.reserve(1));
    }
}
