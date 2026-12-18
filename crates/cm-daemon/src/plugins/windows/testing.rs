//! A pretend app for tests of the windows: one that listens or not, can be opened or not, and
//! remembers what it was told to show.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

pub(in crate::plugins) struct FakeApp {
    pub(in crate::plugins) folder: tempfile::TempDir,
    sockets: AtomicUsize,
    pub(in crate::plugins) listening: watch::Sender<usize>,
    pub(in crate::plugins) can_open: AtomicBool,
    opens: AtomicUsize,
    shown: Mutex<PluginWindows>,
}

impl FakeApp {
    /// One that is open (`listening` 1) or closed (0).
    pub(in crate::plugins) fn new(listening: usize) -> Arc<Self> {
        Arc::new(Self {
            folder: tempfile::tempdir().unwrap(),
            sockets: AtomicUsize::new(1),
            listening: watch::Sender::new(listening),
            can_open: AtomicBool::new(true),
            opens: AtomicUsize::new(0),
            shown: Mutex::default(),
        })
    }

    /// How often it was opened.
    pub(in crate::plugins) fn opens(&self) -> usize {
        self.opens.load(Ordering::SeqCst)
    }

    /// The newest list it heard.
    pub(in crate::plugins) fn shown(&self) -> PluginWindows {
        self.shown.lock().unwrap().clone()
    }
}

#[async_trait]
impl Around for FakeApp {
    fn new_socket(&self) -> PathBuf {
        let number = self.sockets.fetch_add(1, Ordering::SeqCst);
        self.folder.path().join(format!("w{number:06}"))
    }

    fn show(&self, windows: PluginWindows) {
        *self.shown.lock().unwrap() = windows;
    }

    fn listening(&self) -> watch::Receiver<usize> {
        self.listening.subscribe()
    }

    async fn open_app(&self) -> bool {
        self.opens.fetch_add(1, Ordering::SeqCst);
        self.can_open.load(Ordering::SeqCst)
    }

    fn look(&self) -> (Appearance, LanguagePreference) {
        (Appearance::Dark, LanguagePreference::System)
    }

    async fn icon(&self, _plugin: &str) -> Option<PluginImage> {
        None
    }
}
