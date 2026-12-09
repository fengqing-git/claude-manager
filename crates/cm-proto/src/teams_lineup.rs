//! Lineup proposals (陣容建議). See `docs/crew.md`.

use serde::{Deserialize, Serialize};

/// Whether `id` is a lineup proposal id: `l` and five lowercase letters or digits.
pub fn is_lineup_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 6
        && bytes[0] == b'l'
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamLineupState {
    /// Waits for the person.
    Pending,
    /// Applied, as `applied` says.
    Applied,
    Dismissed,
    /// 駕駛員 proposed another lineup for the same goal before this one was decided.
    Superseded,
}
