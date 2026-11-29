//! What the guard tells its owner: items it took out, and changes it could not undo.

use std::path::PathBuf;

use jiff::Timestamp;

use crate::quarantine::Manifest;
pub use crate::quarantine::{ItemKind, ItemState};

/// Something taken out of a shared repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub time: Timestamp,
    pub kind: ItemKind,
    pub folder: PathBuf,
    pub repo: PathBuf,
    pub path: PathBuf,
    /// Configuration names taken out (`*` for a whole file), hook file names, or where a
    /// link pointed.
    pub details: Vec<String>,
    /// Commands of the accounts that could change the folder, such as `claude2`.
    pub accounts: Vec<String>,
    pub state: ItemState,
    pub restorable: bool,
}

impl From<&Manifest> for Item {
    fn from(manifest: &Manifest) -> Self {
        Self {
            id: manifest.id.to_string(),
            time: manifest.time,
            kind: manifest.kind,
            folder: manifest.folder.clone(),
            repo: manifest.repo.clone(),
            path: manifest.path.clone(),
            details: manifest.details.clone(),
            accounts: manifest.accounts.clone(),
            state: manifest.state,
            restorable: manifest.is_restorable(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Something was taken out. `is_new` is false when it joined a recent item for the same
    /// path rather than starting one, which is not worth another notice.
    Taken { item: Item, is_new: bool },
    /// A change could not be undone; git should not be run there until it is checked.
    Failed {
        folder: PathBuf,
        repo: PathBuf,
        path: PathBuf,
        /// One English line, for logs and details.
        detail: String,
        accounts: Vec<String>,
    },
}

/// Why an item could not be put back.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    #[error("there is no item {0}")]
    NotFound(String),
    #[error("item {id} is {state:?}")]
    NotRestorable { id: String, state: ItemState },
    /// The file changed after the guard took the change out; putting it back would
    /// overwrite that.
    #[error("{path} changed after the guard took the change out")]
    Changed { path: PathBuf, saved: PathBuf },
    #[error("could not put the item back")]
    Io(#[from] std::io::Error),
}
