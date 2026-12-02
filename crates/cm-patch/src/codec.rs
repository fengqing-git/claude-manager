//! The blobs: one zstd frame each, with the content size and a checksum in it. A `patch` blob is
//! compressed with the installed file as a reference prefix (what `zstd --patch-from` does), so
//! only what changed costs bytes; decoding needs that same file.

use std::io::{self, Read, Write};

const LEVEL: i32 = 19;
/// 1 GiB: the most a decoder keeps in view, and so the largest old and new file together that
/// a patch covers.
pub(crate) const MAX_WINDOW_LOG: u32 = 30;
/// Whole files get a long window too: some of the app's are hundreds of megabytes.
const FULL_WINDOW_LOG: u32 = 27;
const BUFFER: usize = 1 << 20;

/// Whether a file of `new` bytes can be a patch against one of `old` bytes.
pub(crate) fn fits_window(old: u64, new: u64) -> bool {
    old.saturating_add(new) <= 1 << MAX_WINDOW_LOG
}

/// Compresses `new` (`size` bytes) into `out` against `reference`.
pub(crate) fn encode_patch(
    reference: &[u8],
    new: &mut impl Read,
    size: u64,
    out: impl Write,
) -> io::Result<()> {
    let mut encoder = zstd::stream::write::Encoder::with_ref_prefix(out, LEVEL, reference)?;
    let log = window_log(reference.len() as u64 + size).min(MAX_WINDOW_LOG);
    encoder.window_log(log)?;
    encoder.long_distance_matching(true)?;
    finish(encoder, new, size)
}

/// Compresses all of `new` (`size` bytes) into `out`.
pub(crate) fn encode_full(new: &mut impl Read, size: u64, out: impl Write) -> io::Result<()> {
    let mut encoder = zstd::stream::write::Encoder::new(out, LEVEL)?;
    let log = window_log(size).min(FULL_WINDOW_LOG);
    if log > 23 {
        encoder.window_log(log)?;
        encoder.long_distance_matching(true)?;
    }
    finish(encoder, new, size)
}

fn finish<W: Write>(
    mut encoder: zstd::stream::write::Encoder<'_, W>,
    new: &mut impl Read,
    size: u64,
) -> io::Result<()> {
    encoder.include_checksum(true)?;
    encoder.include_contentsize(true)?;
    encoder.set_pledged_src_size(Some(size))?;
    let copied = io::copy(new, &mut encoder)?;
    if copied != size {
        return Err(io::Error::other("the file changed while it was compressed"));
    }
    encoder.finish()?.flush()
}

/// Decodes one blob into `out`, which must come to exactly `size` bytes.
pub(crate) fn decode(
    blob: impl Read,
    reference: Option<&[u8]>,
    size: u64,
    mut out: impl Write,
) -> io::Result<()> {
    let blob = io::BufReader::new(blob);
    let mut decoder = match reference {
        Some(reference) => zstd::stream::read::Decoder::with_ref_prefix(blob, reference)?,
        None => zstd::stream::read::Decoder::with_buffer(blob)?,
    }
    .single_frame();
    decoder.window_log_max(MAX_WINDOW_LOG)?;
    let mut buffer = vec![0_u8; BUFFER];
    let mut written = 0_u64;
    loop {
        let read = decoder.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        written += read as u64;
        if written > size {
            return Err(io::Error::other("a blob holds more than its file"));
        }
        out.write_all(&buffer[..read])?;
    }
    if written != size {
        return Err(io::Error::other("a blob holds less than its file"));
    }
    out.flush()
}

/// The smallest window that holds `bytes`.
fn window_log(bytes: u64) -> u32 {
    let log = u64::BITS - bytes.max(1).saturating_sub(1).leading_zeros();
    log.max(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(seed: u32, length: usize) -> Vec<u8> {
        let mut state = seed;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect()
    }

    #[test]
    fn a_patch_decodes_only_against_its_reference() {
        let old = bytes(1, 300_000);
        let mut new = old.clone();
        new[1000..1100].copy_from_slice(&bytes(2, 100));
        new.extend_from_slice(b"appended");
        let mut blob = Vec::new();
        encode_patch(&old, &mut new.as_slice(), new.len() as u64, &mut blob).unwrap();
        assert!(blob.len() < 2000, "{}", blob.len());
        let mut decoded = Vec::new();
        decode(blob.as_slice(), Some(&old), new.len() as u64, &mut decoded).unwrap();
        assert_eq!(decoded, new);
        let other = bytes(3, 300_000);
        assert!(
            decode(
                blob.as_slice(),
                Some(&other),
                new.len() as u64,
                &mut Vec::new()
            )
            .is_err()
        );
        assert!(decode(blob.as_slice(), None, new.len() as u64, &mut Vec::new()).is_err());
    }

    #[test]
    fn a_blob_must_hold_exactly_its_file() {
        let new = bytes(4, 5000);
        let mut blob = Vec::new();
        encode_full(&mut new.as_slice(), new.len() as u64, &mut blob).unwrap();
        let mut decoded = Vec::new();
        decode(blob.as_slice(), None, 5000, &mut decoded).unwrap();
        assert_eq!(decoded, new);
        assert!(decode(blob.as_slice(), None, 4999, &mut Vec::new()).is_err());
        assert!(decode(blob.as_slice(), None, 5001, &mut Vec::new()).is_err());
        assert!(decode(&blob[..blob.len() - 1], None, 5000, &mut Vec::new()).is_err());
        let mut short = Vec::new();
        assert!(encode_full(&mut new.as_slice(), 6000, &mut short).is_err());
    }

    #[test]
    fn windows_cover_what_they_hold() {
        assert_eq!(window_log(0), 10);
        assert_eq!(window_log(1 << 20), 20);
        assert_eq!(window_log((1 << 20) + 1), 21);
        assert!(fits_window(1 << 29, 1 << 29));
        assert!(!fits_window(1 << 29, (1 << 29) + 1));
    }
}
