//! Turning SFTP replies into results: status codes become errors (a missing path is
//! `NotFound`, a refused one `PermissionDenied`), server text is sanitised.

use bytes::Bytes;

use crate::error::Error;
use crate::sftp::codec::{self, Reply};

/// A READ reply: data no longer than asked, or `None` at end of file.
pub(crate) fn read_reply(reply: Reply, length: u32) -> Result<Option<Bytes>, Error> {
    match reply {
        Reply::Data(data) if data.len() <= length as usize => Ok(Some(data)),
        Reply::Data(_) => Err(Error::invalid_data("the SFTP server sent more than asked")),
        Reply::Status {
            code: codec::FX_EOF,
            ..
        } => Ok(None),
        other => Err(unexpected(other, "the remote file")),
    }
}

pub(crate) fn expect_ok(reply: Reply, path: &str) -> Result<(), Error> {
    match reply {
        Reply::Status {
            code: codec::FX_OK, ..
        } => Ok(()),
        other => Err(unexpected(other, path)),
    }
}

pub(crate) fn unexpected(reply: Reply, path: &str) -> Error {
    match reply {
        Reply::Status { code, message } => status_error(code, &message, path),
        _ => Error::invalid_data("unexpected SFTP reply"),
    }
}

fn status_error(code: u32, message: &str, path: &str) -> Error {
    use std::io::{Error as IoError, ErrorKind};
    let message: String = message
        .chars()
        .filter(|character| !character.is_control())
        .take(200)
        .collect();
    let detail = if message.is_empty() {
        format!("{path}: SFTP error {code}")
    } else {
        format!("{path}: {message}")
    };
    match code {
        codec::FX_NO_SUCH_FILE => Error::Io(IoError::new(ErrorKind::NotFound, detail)),
        codec::FX_PERMISSION_DENIED => Error::Io(IoError::new(ErrorKind::PermissionDenied, detail)),
        codec::FX_OP_UNSUPPORTED => Error::Io(IoError::new(ErrorKind::Unsupported, detail)),
        codec::FX_EOF => Error::Io(IoError::new(ErrorKind::UnexpectedEof, detail)),
        _ => Error::Remote { detail },
    }
}

pub(crate) fn is_not_found(error: &Error) -> bool {
    matches!(error, Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound)
}
