//! The `.cwasm` files `precompile` writes, which are the only ones `run` loads: Wasmtime's
//! compiled component behind a header that ties it to the component it was compiled from and to
//! this host's Wasmtime and settings.
//!
//! `| "cm-cwasm" | u32 LE header length | header JSON | compiled bytes |`
//!
//! Loading compiled code runs it as native code, so anything that does not check out is refused:
//! another format, another Wasmtime or settings, a size or hash that differs from the header.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::engine::hex;

const MAGIC: &[u8; 8] = b"cm-cwasm";
const FORMAT: u32 = 1;
const MAX_HEADER: usize = 4096;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Header {
    format: u32,
    /// `engine::fingerprint` of the host that compiled it.
    engine: String,
    /// SHA-256 of the `.wasm` it was compiled from.
    source: String,
    /// Length and SHA-256 of the compiled bytes after the header.
    size: u64,
    sha256: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum Stale {
    #[error("not a compiled component of the plugin host")]
    Foreign,
    #[error("compiled in format {0}, not {FORMAT}")]
    Format(u32),
    #[error("compiled by another version or configuration of the plugin host")]
    OtherEngine,
    #[error("its header cannot be read")]
    Header,
    #[error("it is cut short or has bytes added")]
    Size,
    #[error("its contents changed after it was compiled")]
    Changed,
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The file for `compiled`, Wasmtime's output for the `.wasm` whose SHA-256 is `source`.
pub(crate) fn seal(engine: &str, source: &str, compiled: &[u8]) -> Vec<u8> {
    let header = Header {
        format: FORMAT,
        engine: engine.to_owned(),
        source: source.to_owned(),
        size: compiled.len() as u64,
        sha256: sha256(compiled),
    };
    let header = serde_json::to_vec(&header).expect("a header of strings and numbers serializes");
    let length = u32::try_from(header.len()).expect("the header is a few hundred bytes");
    let mut file = Vec::with_capacity(MAGIC.len() + 4 + header.len() + compiled.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&length.to_le_bytes());
    file.extend_from_slice(&header);
    file.extend_from_slice(compiled);
    file
}

/// What `open` found in a file that checks out.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Opened<'a> {
    /// SHA-256 of the `.wasm` it was compiled from.
    pub source: String,
    pub compiled: &'a [u8],
}

/// The compiled bytes of `file`, if this host (`engine`) compiled it and it is unchanged.
pub(crate) fn open<'a>(engine: &str, file: &'a [u8]) -> Result<Opened<'a>, Stale> {
    let rest = file.strip_prefix(MAGIC.as_slice()).ok_or(Stale::Foreign)?;
    let (length, rest) = rest.split_first_chunk::<4>().ok_or(Stale::Header)?;
    let length = u32::from_le_bytes(*length) as usize;
    if length > MAX_HEADER || length > rest.len() {
        return Err(Stale::Header);
    }
    let (header, compiled) = rest.split_at(length);
    let header: Header = serde_json::from_slice(header).map_err(|_| Stale::Header)?;
    if header.format != FORMAT {
        return Err(Stale::Format(header.format));
    }
    if header.engine != engine {
        return Err(Stale::OtherEngine);
    }
    if header.size != compiled.len() as u64 {
        return Err(Stale::Size);
    }
    if header.sha256 != sha256(compiled) {
        return Err(Stale::Changed);
    }
    Ok(Opened {
        source: header.source,
        compiled,
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const ENGINE: &str = "e1";

    #[test]
    fn a_sealed_file_opens_to_what_went_in() {
        let file = seal(ENGINE, "abc", b"compiled");
        assert_eq!(
            open(ENGINE, &file),
            Ok(Opened {
                source: "abc".into(),
                compiled: b"compiled"
            })
        );
    }

    #[test]
    fn anything_else_is_refused_with_its_reason() {
        let file = seal(ENGINE, "abc", b"compiled");
        assert_eq!(open("e2", &file), Err(Stale::OtherEngine));
        assert_eq!(open(ENGINE, b"\0asm\x0d\0\x01\0"), Err(Stale::Foreign));
        assert_eq!(open(ENGINE, &file[..file.len() - 1]), Err(Stale::Size));
        let mut longer = file.clone();
        longer.push(0);
        assert_eq!(open(ENGINE, &longer), Err(Stale::Size));
        let mut changed = file.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(open(ENGINE, &changed), Err(Stale::Changed));
        assert_eq!(open(ENGINE, &file[..10]), Err(Stale::Header));
        let mut huge = MAGIC.to_vec();
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(open(ENGINE, &huge), Err(Stale::Header));
    }

    #[test]
    fn a_header_that_names_other_bytes_is_refused() {
        let file = seal(ENGINE, "abc", b"compiled");
        let forged =
            String::from_utf8_lossy(&file).replace(&sha256(b"compiled"), &sha256(b"other"));
        let mut swapped = forged.into_bytes();
        swapped.truncate(file.len() - b"compiled".len());
        swapped.extend_from_slice(b"compiled");
        assert_eq!(open(ENGINE, &swapped), Err(Stale::Changed));
        let mut format = file.clone();
        let at = String::from_utf8_lossy(&file).find("\"format\":1").unwrap();
        format[at + "\"format\":".len()] = b'2';
        assert_eq!(open(ENGINE, &format), Err(Stale::Format(2)));
    }
}
