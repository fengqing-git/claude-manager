//! Following a task's program live: every source's output is read into the same transcript
//! items (`claude`, `codex`, `gemini`, plain lines), bounded (`bound`), and kept as numbered
//! lines in a file (`record`, `store`); the images given with messages (`images`, `attach`).

pub(crate) mod attach;
pub(crate) mod bound;
pub(crate) mod claude;
pub(crate) mod codex;
pub(crate) mod gemini;
pub(crate) mod images;
pub(crate) mod record;
pub(crate) mod store;

/// A new id for an image or a message: `prefix` and 12 lowercase hex digits.
pub(crate) fn token(prefix: &str) -> String {
    let mut random = [0_u8; 6];
    // The ids only tell apart what one task holds; a clock fallback is enough for that.
    if getrandom::fill(&mut random).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        random.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    let digits: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{prefix}{digits}")
}
