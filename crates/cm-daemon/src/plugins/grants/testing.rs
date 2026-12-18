//! A daemon that is only pretend, for tests of granted sessions.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use cm_model::Language;
use cm_platform::ipc::Stream;
use cm_proto::{ApiError, PluginGrantState, PluginGrantsChanged};
use cm_store::PluginGrantRow;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use uuid::Uuid;

use super::ports::Ports;
use super::{Grants, Passage, Session};

/// Someone is signed in to it, and it remembers everything sessions do to it. Whoever it
/// serves says one byte for hello and is told `k`; each byte after that asks for a method:
/// `a` for one that is allowed, `r` for one that is not, and is answered the same or `x`.
pub(in crate::plugins) struct Desk {
    folder: tempfile::TempDir,
    pub(in crate::plugins) is_signed_in: AtomicBool,
    pub(in crate::plugins) published: Mutex<Vec<PluginGrantsChanged>>,
    /// How often the app was to be open.
    pub(in crate::plugins) shown: AtomicUsize,
    /// How many windows of the app listen: one, until a test says otherwise.
    pub(in crate::plugins) windows: watch::Sender<usize>,
    /// The records, the newest first.
    pub(in crate::plugins) rows: Mutex<Vec<PluginGrantRow>>,
}

impl Desk {
    /// One that `grants` reach from now on.
    pub(in crate::plugins) fn of(grants: &Grants) -> Arc<Self> {
        let desk = Arc::new(Self {
            folder: tempfile::tempdir().unwrap(),
            is_signed_in: AtomicBool::new(true),
            published: Mutex::default(),
            shown: AtomicUsize::new(0),
            windows: watch::Sender::new(1),
            rows: Mutex::default(),
        });
        assert!(grants.ports.set(desk.clone()).is_ok());
        desk
    }

    /// No endpoint can be opened any more.
    pub(super) fn lose_folder(&self) {
        std::fs::remove_dir_all(self.folder.path()).unwrap();
    }

    pub(in crate::plugins) fn last(&self) -> PluginGrantsChanged {
        self.published.lock().unwrap().last().cloned().unwrap()
    }

    /// What the app was told, in short: each session's state with `+` while someone is
    /// connected, or how it ended.
    pub(in crate::plugins) fn told(&self) -> Vec<String> {
        let published = self.published.lock().unwrap();
        let short = |changed: &PluginGrantsChanged| match (&changed.grants[..], &changed.ended) {
            ([open], None) => {
                let state = match open.state {
                    PluginGrantState::Asking => "asking",
                    PluginGrantState::Waiting => "waiting",
                    PluginGrantState::Active => "active",
                };
                format!("{state}{}", if open.connected { "+" } else { "" })
            }
            ([], Some(ended)) => format!("{:?}", ended.reason.unwrap()),
            other => panic!("{other:?}"),
        };
        published.iter().map(short).collect()
    }

    /// The only record, as it was written last.
    pub(in crate::plugins) fn row(&self) -> PluginGrantRow {
        let rows = self.rows.lock().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].clone()
    }
}

#[async_trait]
impl Ports for Desk {
    fn language(&self) -> Language {
        Language::ZhTw
    }

    fn is_signed_in(&self) -> bool {
        self.is_signed_in.load(Ordering::SeqCst)
    }

    fn publish(&self, changed: PluginGrantsChanged) {
        self.published.lock().unwrap().push(changed);
    }

    fn show_app(&self) {
        self.shown.fetch_add(1, Ordering::SeqCst);
    }

    fn windows(&self) -> watch::Receiver<usize> {
        self.windows.subscribe()
    }

    fn endpoint(&self, id: Uuid) -> PathBuf {
        let digits: String = id.simple().to_string().chars().take(6).collect();
        self.folder.path().join(format!("g{digits}"))
    }

    async fn serve(&self, mut stream: Stream, session: Session) {
        let mut asked = [0; 1];
        if !matches!(stream.read(&mut asked).await, Ok(1)) {
            return;
        }
        if stream.write_all(b"k").await.is_err() {
            return;
        }
        session.greeted();
        while matches!(stream.read(&mut asked).await, Ok(1)) {
            let method = match asked[0] {
                b'a' => "system.status",
                _ => "system.shutdown",
            };
            let answer = match session.passage(method, &Value::Null) {
                Passage::Open => asked,
                Passage::Refused(_) => *b"x",
                Passage::Over => return,
            };
            if stream.write_all(&answer).await.is_err() {
                return;
            }
        }
    }

    async fn save(&self, row: PluginGrantRow) {
        let mut rows = self.rows.lock().unwrap();
        match rows.iter_mut().find(|kept| kept.id == row.id) {
            Some(kept) => *kept = row,
            None => rows.insert(0, row),
        }
    }

    async fn saved(&self, limit: usize) -> Result<Vec<PluginGrantRow>, ApiError> {
        let rows = self.rows.lock().unwrap();
        Ok(rows.iter().take(limit).cloned().collect())
    }
}
