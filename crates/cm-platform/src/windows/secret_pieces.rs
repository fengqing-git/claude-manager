//! Secrets larger than one credential. Credential Manager keeps at most 2560 bytes per
//! credential, so `<kind>:<id>` holds how many pieces there are and `<kind>:<id>:<n>` the
//! pieces. The count is written last, so a write cut short reads as nothing stored.

use std::io;

use zeroize::Zeroizing;

use super::credentials::{
    delete_generic_password, get_generic_password, is_not_found, set_generic_password,
};
use super::{SecretError, keychain_error};

const PIECE: usize = 2048;
const MAX_PIECES: usize = 64;

/// Item names start with `kind`: `mcp` for MCP servers, `ssh` for SSH servers.
pub(super) fn read(
    service: &str,
    kind: &str,
    id: &str,
) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
    let Some(count) = count(service, kind, id)? else {
        return Ok(None);
    };
    let mut value = Zeroizing::new(Vec::new());
    for index in 0..count {
        let piece = get_generic_password(service, &format!("{kind}:{id}:{index}"))
            .map(Zeroizing::new)
            .map_err(keychain_error)?;
        value.extend_from_slice(&piece);
    }
    Ok(Some(value))
}

pub(super) fn write(service: &str, kind: &str, id: &str, value: &[u8]) -> Result<(), SecretError> {
    let pieces: Vec<&[u8]> = value.chunks(PIECE).collect();
    if pieces.len() > MAX_PIECES {
        return Err(SecretError::Failed(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the secret exceeds the stored size limit",
        )));
    }
    delete(service, kind, id)?;
    for (index, piece) in pieces.iter().enumerate() {
        set_generic_password(service, &format!("{kind}:{id}:{index}"), piece)
            .map_err(keychain_error)?;
    }
    set_generic_password(
        service,
        &format!("{kind}:{id}"),
        pieces.len().to_string().as_bytes(),
    )
    .map_err(keychain_error)
}

/// Succeeds when nothing is stored. Without a readable count every possible piece goes.
pub(super) fn delete(service: &str, kind: &str, id: &str) -> Result<(), SecretError> {
    let count = count(service, kind, id)
        .ok()
        .flatten()
        .unwrap_or(MAX_PIECES);
    ignore_missing(delete_generic_password(service, &format!("{kind}:{id}")))?;
    for index in 0..count {
        ignore_missing(delete_generic_password(
            service,
            &format!("{kind}:{id}:{index}"),
        ))?;
    }
    Ok(())
}

fn count(service: &str, kind: &str, id: &str) -> Result<Option<usize>, SecretError> {
    let count = match get_generic_password(service, &format!("{kind}:{id}")) {
        Ok(count) => count,
        Err(error) if is_not_found(&error) => return Ok(None),
        Err(error) => return Err(keychain_error(error)),
    };
    std::str::from_utf8(&count)
        .ok()
        .and_then(|count| count.parse::<usize>().ok())
        .filter(|count| *count <= MAX_PIECES)
        .map(Some)
        .ok_or_else(|| {
            SecretError::Failed(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid secret index",
            ))
        })
}

fn ignore_missing(result: io::Result<()>) -> Result<(), SecretError> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if is_not_found(&error) => Ok(()),
        Err(error) => Err(keychain_error(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_oversized_secrets_before_touching_credential_manager() {
        let value = vec![0; PIECE * MAX_PIECES + 1];
        assert!(matches!(
            write("test", "ssh", "id", &value),
            Err(SecretError::Failed(error)) if error.kind() == io::ErrorKind::InvalidInput
        ));
    }
}
