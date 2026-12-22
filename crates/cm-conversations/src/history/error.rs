use std::io;

use super::far::FarError;

/// Why a transcript could not be read as asked. The words name no path and no content, so
/// they can go to a viewer or a log as they are.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("not a session id")]
    BadSession,
    #[error("the conversation's folder could not be opened")]
    Folder(#[source] io::Error),
    /// Missing, a link, or not a plain file.
    #[error("the transcript could not be opened")]
    Open(#[source] io::Error),
    #[error("the transcript could not be read")]
    Read(#[source] io::Error),
    /// It is only in an account's Linux.
    #[error("the transcript could not be read in Linux: {0}")]
    Far(FarError),
    /// Its folder is not the one it was when first opened.
    #[error("the conversation's folder was replaced")]
    Replaced,
    /// The file no longer has what the index found in it.
    #[error("the transcript changed while it was read")]
    Changed,
    #[error("a record is no longer where the transcript had it")]
    Moved(#[source] serde_json::Error),
    #[error("the cursor is not one of this transcript's")]
    BadCursor,
    #[error("the limit is out of range")]
    BadLimit,
    #[error("no such item")]
    NoItem,
    /// No record holds a text that a live conversation let go of, word for word.
    #[error("the record holds no such text")]
    NoText,
    #[error("the offset is not one of this item's")]
    BadOffset,
    #[error("no such image")]
    NoImage,
    #[error("not an image this app shows")]
    UnusableImage,
}

impl HistoryError {
    pub(crate) fn not_a_file() -> Self {
        Self::Open(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a plain file",
        ))
    }
}
