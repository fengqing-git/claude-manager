//! What a held chat may hold: ids only the daemon makes, records within bounds, and terminal
//! sizes small enough that one host's screen stays within a known amount of memory.
//!
//! The base screen keeps 32-byte cells for every column of its rows, its 1000 rows of
//! scrollback and its alternate screen. Held terminals are kept to [`MAX_COLS`] by
//! [`MAX_ROWS`], so that one host's screen takes at most 32 × 400 × (200 + 1000 + 200) bytes,
//! about 17 MiB, beside its 2 MiB of kept output.

use cm_proto::{ChatRecord, MAX_CHAT_RECORD_BYTES, MAX_CHAT_RECORD_DEPTH, TtySize};
use serde_json::Value;

pub(crate) const MAX_COLS: u16 = 400;
pub(crate) const MAX_ROWS: u16 = 200;
/// The longest app version kept from a hello.
const MAX_APP_VERSION_LEN: usize = 64;
/// The longest folder path a host keeps.
pub(crate) const MAX_CWD_LEN: usize = 4096;

/// A new id for a host or an image: 32 lowercase hex digits.
pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Whether `text` could be an id [`new_id`] made; nothing else ever names a file.
pub(crate) fn is_id(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RecordRefused {
    #[error("a chat record is a JSON object")]
    NotObject,
    #[error("a chat record nests at most {MAX_CHAT_RECORD_DEPTH} levels")]
    TooDeep,
    #[error("a chat record is at most {MAX_CHAT_RECORD_BYTES} bytes")]
    TooLarge,
}

pub(crate) fn check_record(record: &ChatRecord) -> Result<(), RecordRefused> {
    if !record.0.is_object() {
        return Err(RecordRefused::NotObject);
    }
    if depth(&record.0) > MAX_CHAT_RECORD_DEPTH {
        return Err(RecordRefused::TooDeep);
    }
    let length = serde_json::to_vec(&record.0).map_or(usize::MAX, |bytes| bytes.len());
    if length > MAX_CHAT_RECORD_BYTES {
        return Err(RecordRefused::TooLarge);
    }
    Ok(())
}

/// Levels of objects and arrays; the parser already refused anything past its own limit.
fn depth(value: &Value) -> usize {
    let mut deepest = 0;
    let mut pending = vec![(value, 1)];
    while let Some((value, level)) = pending.pop() {
        let children: Box<dyn Iterator<Item = &Value>> = match value {
            Value::Object(map) => Box::new(map.values()),
            Value::Array(items) => Box::new(items.iter()),
            _ => continue,
        };
        deepest = deepest.max(level);
        pending.extend(children.map(|child| (child, level + 1)));
    }
    deepest
}

/// A version as a hello gave it, when it is short printable ASCII.
pub(crate) fn app_version(version: &str) -> Option<String> {
    let is_plain = !version.is_empty()
        && version.len() <= MAX_APP_VERSION_LEN
        && version.bytes().all(|byte| (0x21..0x7f).contains(&byte));
    is_plain.then(|| version.to_owned())
}

/// The size a held terminal gets: at most [`MAX_COLS`] by [`MAX_ROWS`].
pub(crate) fn clamp(size: TtySize) -> TtySize {
    TtySize {
        cols: size.cols.clamp(1, MAX_COLS),
        rows: size.rows.clamp(1, MAX_ROWS),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ids_are_what_the_daemon_makes() {
        let id = new_id();
        assert!(is_id(&id), "{id}");
        assert_ne!(id, new_id());
        for refused in [
            "",
            "../x",
            &id.to_uppercase(),
            &format!("{id}0"),
            "g".repeat(32).as_str(),
        ] {
            assert!(!is_id(refused), "{refused}");
        }
    }

    #[test]
    fn records_are_bounded_objects() {
        assert_eq!(check_record(&ChatRecord(json!({"v": 1}))), Ok(()));
        assert_eq!(
            check_record(&ChatRecord(json!([1]))),
            Err(RecordRefused::NotObject)
        );
        let mut nested = json!({});
        for _ in 1..MAX_CHAT_RECORD_DEPTH {
            nested = json!({ "a": nested });
        }
        assert_eq!(check_record(&ChatRecord(nested.clone())), Ok(()));
        assert_eq!(
            check_record(&ChatRecord(json!({ "a": [nested] }))),
            Err(RecordRefused::TooDeep)
        );
        let big = "x".repeat(MAX_CHAT_RECORD_BYTES);
        assert_eq!(
            check_record(&ChatRecord(json!({ "draft": big }))),
            Err(RecordRefused::TooLarge)
        );
    }

    #[test]
    fn terminals_stay_within_the_bound() {
        let clamped = clamp(TtySize {
            cols: 2000,
            rows: 2000,
        });
        assert_eq!((clamped.cols, clamped.rows), (MAX_COLS, MAX_ROWS));
        let kept = clamp(TtySize {
            cols: 120,
            rows: 40,
        });
        assert_eq!((kept.cols, kept.rows), (120, 40));
    }

    #[test]
    fn app_versions_are_short_words() {
        assert_eq!(app_version("0.1.41").as_deref(), Some("0.1.41"));
        for refused in ["", "1 2", "é", &"1".repeat(65)] {
            assert_eq!(app_version(refused), None, "{refused:?}");
        }
    }
}
