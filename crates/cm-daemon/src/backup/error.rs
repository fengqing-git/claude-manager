//! Why a backup could not be written or read. Messages never contain a password or the
//! decrypted contents.

use std::io;
use std::path::{Path, PathBuf};

use cm_model::ValidationError;
use cm_proto::{ApiError, ErrorCode};
use thiserror::Error;

use crate::errors::{Chain, IntoApiError, internal};

#[derive(Debug, Error)]
pub(crate) enum BackupError {
    #[error("{} does not exist", path.display())]
    NotFound { path: PathBuf },
    #[error("{} already exists", path.display())]
    Exists { path: PathBuf },
    #[error("access to {} was denied", path.display())]
    Denied {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("there is no room to write {}", path.display())]
    NoSpace {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not read or write {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the backup password is wrong")]
    WrongPassword,
    #[error("the backup is damaged")]
    Corrupt(#[source] Damage),
    #[error("the backup is {format:?} version {version}, which this version can't read")]
    Unsupported { format: String, version: u32 },
    #[error("could not encrypt the backup")]
    Encrypt(#[source] age::EncryptError),
    #[error("could not encode the backup")]
    Encode(#[source] serde_json::Error),
}

/// What is wrong with a damaged backup.
#[derive(Debug, Error)]
pub(crate) enum Damage {
    #[error("the file is larger than 16 MiB")]
    TooLarge,
    #[error("it is not a regular file")]
    NotAFile,
    #[error("it is not an age file protected by a password")]
    NotPasswordProtected,
    #[error("its encryption header is invalid")]
    Header(#[source] age::DecryptError),
    #[error("the encrypted contents are cut short or were altered")]
    Contents(#[source] io::Error),
    /// The parser's own message is left out: it may quote the decrypted text.
    #[error("the contents are not valid at line {line}, column {column}")]
    Json { line: usize, column: usize },
    /// Preferences hold no secrets, so the parser's message is kept.
    #[error("the preferences are not valid")]
    Preferences(#[source] serde_json::Error),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{reason}")]
    Rule {
        reason: &'static str,
        #[source]
        source: ValidationError,
    },
}

impl BackupError {
    /// Classifies a failed file operation on `path`.
    pub(crate) fn file(path: &Path, source: io::Error) -> Self {
        let path = path.to_owned();
        match source.kind() {
            io::ErrorKind::NotFound => Self::NotFound { path },
            io::ErrorKind::AlreadyExists => Self::Exists { path },
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Self::Denied { path, source }
            }
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::NoSpace { path, source }
            }
            _ => Self::Io { path, source },
        }
    }

    pub(crate) fn invalid(reason: &'static str) -> Self {
        Self::Corrupt(Damage::Invalid(reason))
    }

    /// For `map_err`: a value in the backup breaks a domain rule.
    pub(crate) fn rule(reason: &'static str) -> impl FnOnce(ValidationError) -> Self {
        move |source| Self::Corrupt(Damage::Rule { reason, source })
    }

    pub(crate) fn json(error: &serde_json::Error) -> Self {
        Self::Corrupt(Damage::Json {
            line: error.line(),
            column: error.column(),
        })
    }
}

impl IntoApiError for BackupError {
    fn into_api(self) -> ApiError {
        let message = self.to_string();
        match self {
            Self::NotFound { path } => ApiError::not_found("backup", path.display()),
            Self::Exists { path } => ApiError::new(ErrorCode::BackupFileExists, message)
                .with_param("path", path.display()),
            Self::Denied { path, .. } => ApiError::new(ErrorCode::FolderAccessDenied, message)
                .with_param("path", path.display()),
            Self::NoSpace { .. } => ApiError::new(ErrorCode::NotEnoughDisk, message),
            Self::WrongPassword => ApiError::new(ErrorCode::BackupWrongPassword, message),
            Self::Corrupt(_) => {
                tracing::warn!(error = %Chain(&self), "refused a backup");
                ApiError::new(ErrorCode::BackupCorrupt, message)
            }
            Self::Unsupported { version, .. } => {
                tracing::warn!(error = %Chain(&self), "refused a backup");
                ApiError::new(ErrorCode::BackupUnsupportedVersion, message)
                    .with_param("version", version)
            }
            other @ (Self::Io { .. } | Self::Encrypt(_) | Self::Encode(_)) => {
                internal("a backup failed", &other)
            }
        }
    }
}
