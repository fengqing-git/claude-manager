//! Files the person pastes or drops. One inside a folder this account shares is handed over by
//! its path, which Linux sees the same; any other is sent over the stream first, in the lane
//! behind input, and handed over as sent. Links are resolved first, so a link in a shared
//! folder to a file outside it is sent, not trusted; folders outside shared ones are refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use cm_desktop_wire::{
    FileRef, MAX_FILE_BYTES, MAX_FILE_CHUNK, MAX_FILE_NAME_BYTES, ToGuest, encode,
    is_absolute_clean, is_file_name,
};
use cm_model::InstanceId;
use cm_proto::method::FolderList;
use cm_proto::{ApiError, ErrorCode, FolderState};
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, oneshot};

use super::outbox::Bulk;
use crate::link::DaemonLink;

/// Bytes read and sent at a time: small enough that input waits little behind one.
const CHUNK: usize = 1 << 20;
const _: () = assert!(CHUNK <= MAX_FILE_CHUNK);

/// The folders the account shares, resolved.
#[derive(Debug, Default, Clone)]
pub(super) struct Shares(Vec<PathBuf>);

impl Shares {
    /// Without the daemon (or with the development socket), nothing is shared: files are sent.
    pub(super) async fn of(link: &DaemonLink, instance: InstanceId) -> Self {
        let folders = match link.call_typed::<FolderList>(()).await {
            Ok(folders) => folders,
            Err(error) => {
                tracing::debug!(code = %error.code, "no shared folders to hand files over by");
                return Self::default();
            }
        };
        let roots: Vec<PathBuf> = folders
            .into_iter()
            .filter(|folder| {
                folder.state == FolderState::Ok
                    && (folder.instances.contains(&instance)
                        || folder.workspace_of == Some(instance))
            })
            .map(|folder| PathBuf::from(folder.path))
            .collect();
        let resolved = tokio::task::spawn_blocking(move || {
            roots
                .iter()
                .filter_map(|root| std::fs::canonicalize(root).ok())
                .collect()
        })
        .await
        .unwrap_or_default();
        Self(resolved)
    }

    /// Whether a resolved path is inside a shared folder.
    pub(super) fn contains(&self, resolved: &Path) -> bool {
        self.0.iter().any(|root| resolved.starts_with(root))
    }

    /// Where Linux sees a resolved path, if it is inside a shared folder.
    fn linux_path(&self, resolved: &Path) -> Option<String> {
        if !self.contains(resolved) {
            return None;
        }
        cm_model::guest_path(resolved).filter(|path| is_absolute_clean(path))
    }
}

/// How a file reaches Linux.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Placement {
    Shared(String),
    Send {
        source: PathBuf,
        name: String,
        size: u64,
    },
}

/// Decides for one path; blocking. The reason is fixed text, never the path.
pub(super) fn place(path: &Path, shares: &Shares) -> Result<Placement, &'static str> {
    let resolved = std::fs::canonicalize(path).map_err(|_| "file not found")?;
    let metadata = std::fs::metadata(&resolved).map_err(|_| "file not readable")?;
    if let Some(linux) = shares.linux_path(&resolved) {
        return Ok(Placement::Shared(linux));
    }
    if metadata.is_dir() {
        return Err("a folder outside the shared ones can't be sent yet");
    }
    if !metadata.is_file() {
        return Err("not a regular file");
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err("file too large to send");
    }
    Ok(Placement::Send {
        source: resolved,
        name: plain_name(path),
        size: metadata.len(),
    })
}

/// The name the person sees, as Linux will name the copy.
fn plain_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_file_name(&name) {
        return name;
    }
    let mut clean: String = name
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '/' | '\\') {
                '_'
            } else {
                character
            }
        })
        .collect();
    while clean.len() > MAX_FILE_NAME_BYTES {
        clean.pop();
    }
    if is_file_name(&clean) {
        clean
    } else {
        "file".to_owned()
    }
}

/// One paste's or drop's files on their way.
pub(super) struct Upload {
    pub(super) paths: Vec<PathBuf>,
    pub(super) shares: Shares,
    pub(super) bulk: mpsc::Sender<Bulk>,
    pub(super) transfers: Arc<AtomicU32>,
    pub(super) cancel: Arc<AtomicBool>,
}

impl Upload {
    /// Sends what needs sending and says how Linux finds each file, once all of it was
    /// written. Files that can't go are left out; none at all is an error.
    pub(super) async fn run(self) -> Result<Vec<FileRef>, ApiError> {
        let mut files = Vec::new();
        for path in &self.paths {
            let shares = self.shares.clone();
            let path = path.clone();
            let placement = tokio::task::spawn_blocking(move || place(&path, &shares))
                .await
                .map_err(|_| ApiError::internal("a file check did not finish"))?;
            match placement {
                Ok(Placement::Shared(path)) => files.push(FileRef::Shared { path }),
                Ok(Placement::Send { source, name, size }) => {
                    let transfer = self.transfers.fetch_add(1, Ordering::Relaxed);
                    if self.send(&source, name, size, transfer).await? {
                        files.push(FileRef::Sent { transfer });
                    }
                }
                Err(reason) => tracing::info!(reason, "left a file out of a paste or drop"),
            }
        }
        if files.is_empty() {
            return Err(ApiError::invalid_request(
                "none of these files can go to Linux; each one's reason is logged",
            ));
        }
        let (done, written) = oneshot::channel();
        self.queue(Bulk::Written(done)).await?;
        written.await.map_err(|_| ApiError::disconnected())?;
        Ok(files)
    }

    /// False when the file changed size while it was read: Linux drops it.
    async fn send(
        &self,
        source: &Path,
        name: String,
        size: u64,
        transfer: u32,
    ) -> Result<bool, ApiError> {
        let Ok(mut file) = tokio::fs::File::open(source).await else {
            tracing::info!("a file to send could not be opened");
            return Ok(false);
        };
        self.message(
            &ToGuest::FileBegin {
                transfer,
                name,
                size,
            },
            &[],
        )
        .await?;
        let mut remaining = size;
        let mut buffer = vec![0; CHUNK];
        while remaining > 0 {
            if self.cancel.load(Ordering::Relaxed) {
                self.message(&ToGuest::FileAbort { transfer }, &[]).await?;
                return Err(cancelled());
            }
            let want = usize::try_from(remaining.min(CHUNK as u64)).unwrap_or(CHUNK);
            let read = match file.read(&mut buffer[..want]).await {
                Ok(0) | Err(_) => {
                    tracing::info!("a file to send changed while it was read");
                    self.message(&ToGuest::FileAbort { transfer }, &[]).await?;
                    return Ok(false);
                }
                Ok(read) => read,
            };
            self.message(&ToGuest::FileChunk { transfer }, &buffer[..read])
                .await?;
            remaining -= read as u64;
        }
        self.message(&ToGuest::FileEnd { transfer }, &[]).await?;
        Ok(true)
    }

    async fn message(&self, message: &ToGuest, payload: &[u8]) -> Result<(), ApiError> {
        message
            .validate()
            .and_then(|()| message.validate_payload(payload.len()))
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let bytes =
            encode(message, payload).map_err(|error| ApiError::internal(error.to_string()))?;
        self.queue(Bulk::Bytes(bytes)).await
    }

    async fn queue(&self, item: Bulk) -> Result<(), ApiError> {
        self.bulk
            .send(item)
            .await
            .map_err(|_| ApiError::disconnected())
    }
}

/// The window went away or the session ended while files were on their way.
pub(super) fn cancelled() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "the paste or drop was cancelled")
}

#[cfg(test)]
pub(super) mod tests {
    use cm_desktop_wire::{Decoder, ToGuest};

    use super::*;

    pub(in crate::desktop) fn shares(roots: &[&Path]) -> Shares {
        Shares(
            roots
                .iter()
                .map(|root| std::fs::canonicalize(root).unwrap())
                .collect(),
        )
    }

    #[test]
    fn hands_over_files_in_shared_folders_by_path_and_sends_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        let other = folder.path().join("other");
        std::fs::create_dir_all(shared.join("sub")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(shared.join("sub/a.png"), b"png").unwrap();
        std::fs::write(other.join("b.txt"), b"text").unwrap();
        let shares = shares(&[&shared]);

        let inside = std::fs::canonicalize(shared.join("sub/a.png")).unwrap();
        assert_eq!(
            place(&shared.join("sub/a.png"), &shares),
            Ok(Placement::Shared(cm_model::guest_path(&inside).unwrap()))
        );
        assert!(
            matches!(
                place(&shared.join("sub"), &shares),
                Ok(Placement::Shared(_))
            ),
            "a shared folder is handed over too"
        );
        assert_eq!(
            place(&other.join("b.txt"), &shares),
            Ok(Placement::Send {
                source: std::fs::canonicalize(other.join("b.txt")).unwrap(),
                name: "b.txt".to_owned(),
                size: 4
            })
        );
        assert!(
            place(&other, &shares).is_err(),
            "folders outside are refused"
        );
        assert!(place(&other.join("missing"), &shares).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn sends_what_a_link_in_a_shared_folder_points_outside_it() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(folder.path().join("secret.txt"), b"s").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret.txt"), shared.join("link.txt"))
            .unwrap();
        let placement = place(&shared.join("link.txt"), &shares(&[&shared])).unwrap();
        assert!(
            matches!(&placement, Placement::Send { name, .. } if name == "link.txt"),
            "{placement:?}"
        );
    }

    #[test]
    fn names_a_sent_copy_plainly() {
        assert_eq!(plain_name(Path::new("/a/報告 v2.pdf")), "報告 v2.pdf");
        assert_eq!(plain_name(Path::new("/a/b\nc")), "b_c");
        assert_eq!(plain_name(Path::new("/")), "file");
    }

    #[tokio::test]
    async fn sends_a_file_in_chunks_and_says_so_once_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("big.bin");
        let content: Vec<u8> = (0..(CHUNK * 2 + 10))
            .map(|index| (index % 251) as u8)
            .collect();
        std::fs::write(&path, &content).unwrap();
        let (bulk, mut lane) = mpsc::channel(4);
        let upload = Upload {
            paths: vec![path],
            shares: Shares::default(),
            bulk,
            transfers: Arc::new(AtomicU32::new(7)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let running = tokio::spawn(upload.run());
        let mut decoder = Decoder::new();
        let mut received = Vec::new();
        let mut kinds = Vec::new();
        while let Some(item) = lane.recv().await {
            match item {
                Bulk::Bytes(bytes) => decoder.push(&bytes),
                Bulk::Written(done) => {
                    let _ = done.send(());
                    break;
                }
            }
            while let Some((message, payload)) = decoder.next::<ToGuest>().unwrap() {
                if let ToGuest::FileChunk { transfer: 7 } = message {
                    received.extend_from_slice(&payload);
                }
                kinds.push(message);
            }
        }
        assert_eq!(
            running.await.unwrap().unwrap(),
            [FileRef::Sent { transfer: 7 }]
        );
        assert_eq!(received, content);
        assert!(
            matches!(kinds.first(), Some(ToGuest::FileBegin { transfer: 7, size, .. }) if *size == content.len() as u64)
        );
        assert_eq!(kinds.last(), Some(&ToGuest::FileEnd { transfer: 7 }));
        assert_eq!(kinds.len(), 5, "begin, three chunks, end");
    }

    #[tokio::test]
    async fn aborts_a_file_when_the_window_goes_away() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("big.bin");
        // Longer than the lane holds, so the upload is still reading when it is cancelled.
        std::fs::write(&path, vec![1; CHUNK * 8]).unwrap();
        let (bulk, mut lane) = mpsc::channel(4);
        let cancel = Arc::new(AtomicBool::new(false));
        let upload = Upload {
            paths: vec![path],
            shares: Shares::default(),
            bulk,
            transfers: Arc::new(AtomicU32::new(1)),
            cancel: Arc::clone(&cancel),
        };
        let running = tokio::spawn(upload.run());
        let mut decoder = Decoder::new();
        let mut last = None;
        while let Some(Bulk::Bytes(bytes)) = lane.recv().await {
            decoder.push(&bytes);
            while let Some((message, _)) = decoder.next::<ToGuest>().unwrap() {
                if matches!(message, ToGuest::FileChunk { .. }) {
                    cancel.store(true, Ordering::Relaxed);
                }
                last = Some(message);
            }
        }
        assert_eq!(last, Some(ToGuest::FileAbort { transfer: 1 }));
        assert_eq!(
            running.await.unwrap().unwrap_err().code,
            ErrorCode::Cancelled
        );
    }
}
