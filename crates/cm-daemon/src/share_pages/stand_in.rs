//! An in-memory share server for unit tests: keeps uploads and pages, and fails on cue so the
//! upload's resuming and cleanup can be watched. `tests/share_pages.rs` uses the fake account
//! server over HTTP instead.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use cm_proto::{ApiError, ErrorCode, SharePageStatus};
use jiff::Timestamp;

use super::server::{Change, Listing, NewPage, Page, Server, Upload, Usage};
use crate::auth::Refusal;

/// A failure the stand-in gives once, at the next matching request.
#[derive(Debug, Clone)]
pub(crate) enum Fault {
    /// The chunk is kept, but its answer never arrives.
    LoseChunkAnswer,
    /// The next chunk finds an earlier one for the same upload still arriving.
    Busy,
    /// Creating or changing the page finds the zip damaged; the upload is dropped.
    Checksum,
    /// Creating or changing the page is refused with this code and params.
    Refuse(&'static str, Vec<(&'static str, String)>),
}

#[derive(Default)]
struct State {
    uploads: BTreeMap<String, (u64, Vec<u8>)>,
    pages: Vec<(Page, Vec<u8>)>,
    faults: VecDeque<Fault>,
    started: usize,
    chunks: usize,
}

pub(crate) struct StandIn {
    state: Mutex<State>,
    /// Who is signed in; `None` when nobody is.
    user: Mutex<Option<String>>,
    chunk: u64,
}

impl StandIn {
    /// Signed in, taking chunks of at most `chunk` bytes.
    pub(crate) fn new(chunk: u64) -> Self {
        Self {
            state: Mutex::default(),
            user: Mutex::new(Some("user-1".to_owned())),
            chunk,
        }
    }

    pub(crate) fn sign_out(&self) {
        *self.user.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn sign_in_as(&self, user: &str) {
        *self.user.lock().unwrap_or_else(PoisonError::into_inner) = Some(user.to_owned());
    }

    pub(crate) fn fail(&self, fault: Fault) {
        self.lock().faults.push_back(fault);
    }

    /// Every page with the zip it was made from.
    pub(crate) fn pages(&self) -> Vec<(Page, Vec<u8>)> {
        self.lock().pages.clone()
    }

    /// Uploads still kept, uploads started and chunks received.
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let state = self.lock();
        (state.uploads.len(), state.started, state.chunks)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn refusal(code: &str, params: &[(&str, String)]) -> Refusal {
    Refusal {
        error: ApiError::new(
            ErrorCode::Internal,
            format!("the account server answered {code}"),
        ),
        code: Some(code.to_owned()),
        params: params
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    }
}

fn unreachable() -> Refusal {
    super::server::local(ApiError::new(ErrorCode::ServerUnreachable, "unreachable"))
}

impl State {
    /// The finished upload's zip, used up; or the refusal a fault calls for.
    fn take(&mut self, upload: &str) -> Result<Vec<u8>, Refusal> {
        let (size, received) = self
            .uploads
            .get(upload)
            .cloned()
            .ok_or_else(|| refusal("not_found", &[]))?;
        if received.len() as u64 != size {
            return Err(refusal(
                "conflict",
                &[
                    ("reason", "incomplete".into()),
                    ("received", received.len().to_string()),
                ],
            ));
        }
        match self.faults.front().cloned() {
            Some(Fault::Checksum) => {
                self.faults.pop_front();
                self.uploads.remove(upload);
                return Err(refusal("conflict", &[("reason", "checksum".into())]));
            }
            Some(Fault::Refuse(code, params)) => {
                self.faults.pop_front();
                return Err(refusal(code, &params));
            }
            _ => {}
        }
        self.uploads.remove(upload);
        Ok(received)
    }
}

#[async_trait]
impl Server for StandIn {
    fn signed_in_user(&self) -> Option<Option<String>> {
        self.user
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .map(Some)
    }

    async fn start_upload(&self, size: u64, _sha256: &str) -> Result<Upload, Refusal> {
        let mut state = self.lock();
        state.started += 1;
        let id = uuid::Uuid::new_v4().to_string();
        state.uploads.insert(id.clone(), (size, Vec::new()));
        Ok(Upload {
            id,
            received_bytes: 0,
            max_chunk_bytes: self.chunk,
        })
    }

    async fn send_chunk(&self, upload: &str, offset: u64, bytes: Vec<u8>) -> Result<u64, Refusal> {
        let mut state = self.lock();
        state.chunks += 1;
        if matches!(state.faults.front(), Some(Fault::Busy)) {
            state.faults.pop_front();
            return Err(refusal("conflict", &[("reason", "busy".into())]));
        }
        let lose = matches!(state.faults.front(), Some(Fault::LoseChunkAnswer));
        let (_, received) = state
            .uploads
            .get_mut(upload)
            .ok_or_else(|| refusal("not_found", &[]))?;
        if offset != received.len() as u64 {
            let at = received.len().to_string();
            return Err(refusal(
                "conflict",
                &[("reason", "offset".into()), ("received", at)],
            ));
        }
        received.extend_from_slice(&bytes);
        let now = received.len() as u64;
        if lose {
            state.faults.pop_front();
            return Err(unreachable());
        }
        Ok(now)
    }

    async fn drop_upload(&self, upload: &str) {
        self.lock().uploads.remove(upload);
    }

    async fn create(&self, page: &NewPage) -> Result<Page, Refusal> {
        let mut state = self.lock();
        let zip = state.take(&page.upload_id)?;
        let id = uuid::Uuid::new_v4().to_string();
        let slug: String = id.replace('-', "")[..12].to_owned();
        let now = Timestamp::now();
        let made = Page {
            url: format!("https://cmc.moe/{slug}"),
            id,
            slug,
            title: page.title.clone(),
            enabled: true,
            locked: false,
            status: SharePageStatus::Active,
            expires_at: page.expires_at,
            created_at: now,
            updated_at: now,
            bytes: zip.len() as u64,
            files: 1,
            account: page.account.clone(),
        };
        state.pages.push((made.clone(), zip));
        Ok(made)
    }

    async fn change(&self, id: &str, change: &Change) -> Result<Page, Refusal> {
        let mut state = self.lock();
        let zip = match &change.upload_id {
            Some(upload) => Some(state.take(upload)?),
            None => None,
        };
        let (page, kept) = state
            .pages
            .iter_mut()
            .find(|(page, _)| page.id == id)
            .ok_or_else(|| refusal("not_found", &[]))?;
        if change.enabled == Some(true) && page.locked {
            return Err(refusal("page_locked", &[]));
        }
        if let Some(title) = &change.title {
            page.title.clone_from(title);
        }
        if let Some(expires_at) = change.expires_at {
            page.expires_at = expires_at;
        }
        if let Some(enabled) = change.enabled {
            page.enabled = enabled;
            page.status = if enabled {
                SharePageStatus::Active
            } else {
                SharePageStatus::Disabled
            };
        }
        if let Some(zip) = zip {
            *kept = zip;
        }
        page.updated_at = Timestamp::now();
        Ok(page.clone())
    }

    async fn list(&self) -> Result<Listing, Refusal> {
        let state = self.lock();
        let pages: Vec<Page> = state
            .pages
            .iter()
            .rev()
            .map(|(page, _)| page.clone())
            .collect();
        let bytes = pages.iter().map(|page| page.bytes).sum();
        Ok(Listing {
            usage: Usage {
                pages: u32::try_from(pages.len()).unwrap_or(u32::MAX),
                bytes,
                quota_bytes: 50 * 1024 * 1024,
                max_pages: 100,
            },
            pages,
        })
    }

    async fn delete(&self, id: &str) -> Result<(), Refusal> {
        let mut state = self.lock();
        let before = state.pages.len();
        state.pages.retain(|(page, _)| page.id != id);
        if state.pages.len() == before {
            return Err(refusal("not_found", &[]));
        }
        Ok(())
    }
}
