//! Pasting on this computer: clipboard data and files become the selection the app pastes
//! from; sent files land in this session's own folder first.

use std::path::{Path, PathBuf};

use cm_desktop_wire::{ClipboardItem, FileRef};

use crate::linux::state::{Ending, State};
use crate::offer::Offer;
use crate::transfers::{self, STALE_AFTER, TransferError, Transfers};

/// Where sent files go: `~/.cache/cm-desktop/transfers/<session>`.
pub(crate) fn transfers_for(session_dir: &Path) -> Transfers {
    let parent = std::env::var_os("HOME")
        .map(|home| Path::new(&home).join(".cache/cm-desktop/transfers"))
        .unwrap_or_else(|| session_dir.join("transfers"));
    transfers::remove_stale(&parent, STALE_AFTER);
    let name = session_dir
        .file_name()
        .map_or_else(|| "session".into(), |name| name.to_os_string());
    Transfers::new(parent.join(name))
}

impl State {
    /// `clipboard_offer`: every item and file, offered for the paste that follows.
    pub fn clipboard_offer(&mut self, items: &[ClipboardItem], files: &[FileRef], payload: &[u8]) {
        let mut offset = 0usize;
        let mut data = Vec::with_capacity(items.len());
        for item in items {
            let end = offset + item.len as usize;
            let Some(bytes) = payload.get(offset..end) else {
                return;
            };
            data.push((item.mime.clone(), bytes.to_vec()));
            offset = end;
        }
        let paths = self.resolve_files(files);
        let paste = Offer::build(data, &paths);
        if !paste.is_empty() {
            self.set_host_selection(paste);
        }
    }

    pub fn file_begin(&mut self, transfer: u32, name: &str, size: u64) {
        let result = self.transfers.begin(transfer, name, size);
        self.check_transfer(result);
    }

    pub fn file_chunk(&mut self, transfer: u32, bytes: &[u8]) {
        let result = self.transfers.chunk(transfer, bytes);
        self.check_transfer(result);
    }

    pub fn file_end(&mut self, transfer: u32) {
        let result = self.transfers.end(transfer);
        self.check_transfer(result);
    }

    /// A broken transfer breaks the rules of the stream: the session ends, as for any invalid
    /// message.
    fn check_transfer(&mut self, result: Result<(), TransferError>) {
        if let Err(error) = result {
            eprintln!("cm-desktop-display: ending the session: {error}");
            self.ending.get_or_insert(Ending::Failed);
        }
    }

    /// Paths Linux can open for pasted or dropped files: sent files of this session that
    /// arrived whole, and shared ones inside a shared folder.
    pub fn resolve_files(&self, files: &[FileRef]) -> Vec<String> {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo")
            .map(|mountinfo| transfers::shared_mounts(&mountinfo))
            .unwrap_or_default();
        let mut skipped = 0;
        let paths: Vec<String> = files
            .iter()
            .filter_map(|file| {
                let path: Option<PathBuf> = match file {
                    FileRef::Sent { transfer } => {
                        self.transfers.finished(*transfer).map(Path::to_path_buf)
                    }
                    FileRef::Shared { path } => transfers::shared_path(path, &mounts),
                };
                let path = path.and_then(|path| path.into_os_string().into_string().ok());
                if path.is_none() {
                    skipped += 1;
                }
                path
            })
            .collect();
        if skipped > 0 {
            eprintln!("cm-desktop-display: left out {skipped} files that are not in Linux");
        }
        paths
    }
}
