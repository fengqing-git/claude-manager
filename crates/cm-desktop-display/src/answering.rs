//! Whether a Claude Code is answering, by what it registers of itself in
//! `~/.claude/sessions/<pid>.json` (read as `cm-conversations` reads it).

use serde_json::Value;

/// Only `busy` is an answer under way: one that waits for the person (`waiting`), has only a
/// command in the background (`shell`) or is idle has nothing to cut off. Whatever cannot be
/// read counts as none.
pub(crate) fn is_answering(registration: &[u8], pid: i32) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(registration) else {
        return false;
    };
    value.get("pid").and_then(Value::as_i64) == Some(i64::from(pid))
        && value.get("status").and_then(Value::as_str) == Some("busy")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_claude_code_of_that_process_is_answering() {
        let registration = |status: &str| {
            format!(r#"{{"pid":42,"sessionId":"x","status":"{status}","cwd":"/w"}}"#).into_bytes()
        };
        assert!(is_answering(&registration("busy"), 42));
        assert!(!is_answering(&registration("busy"), 43), "another process");
        for status in ["idle", "waiting", "shell", ""] {
            assert!(!is_answering(&registration(status), 42), "{status}");
        }
        for unreadable in [
            &b""[..],
            b"{",
            b"[]",
            br#"{"pid":42}"#,
            br#"{"status":"busy"}"#,
        ] {
            assert!(!is_answering(unreadable, 42));
        }
    }
}
