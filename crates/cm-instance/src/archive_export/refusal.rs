//! Why the isolated copier refused: `{"complete":false,"error":"<code>","tool":"<tool>"}`,
//! both names from the copier's fixed vocabularies (`vocabulary.rs`).

use super::vocabulary;
use crate::error::InstanceError;

/// What a failed export reports when the copier found the Linux file system itself damaged.
const DAMAGED_ACTION: &str = "reading the Linux file system";

/// Codes that prove the Linux file system is damaged: it records errors itself, or e2fsck
/// found errors in it. A replay that could not run proves nothing and is not among them.
const DAMAGED: &[&str] = &["source_filesystem_errors", "source_filesystem_damaged"];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    pub code: &'static str,
    pub tool: Option<&'static str>,
}

impl Refusal {
    /// The worker is not trusted: its names are kept only when they are in the copier's
    /// vocabulary and read as `other` otherwise, so nothing it chose can reach the log.
    pub fn parse(output: &[u8]) -> Option<Self> {
        let answer: serde_json::Value = serde_json::from_slice(output).ok()?;
        if answer.get("schema")?.as_u64()? != 1 || answer.get("complete")?.as_bool()? {
            return None;
        }
        Some(Self {
            code: vocabulary::code(answer.get("error")?.as_str()?),
            tool: answer
                .get("tool")
                .and_then(serde_json::Value::as_str)
                .map(vocabulary::tool),
        })
    }

    /// Logs the refusal and turns it into the export's error.
    pub fn into_error(self, step: &'static str) -> InstanceError {
        tracing::warn!(
            step,
            code = self.code,
            tool = self.tool,
            "the isolated disk copier refused"
        );
        let action = if DAMAGED.contains(&self.code) {
            DAMAGED_ACTION
        } else {
            "excluding conversations from the exported disk"
        };
        InstanceError::GuestCommand {
            action,
            detail: self.code.to_owned(),
        }
    }
}

/// Whether an export failed because the account's Linux file system is damaged.
pub fn export_found_damaged_disk(error: &InstanceError) -> bool {
    matches!(
        error,
        InstanceError::GuestCommand {
            action: DAMAGED_ACTION,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use super::*;

    fn parse(value: serde_json::Value) -> Option<Refusal> {
        Refusal::parse(format!("{value}\n").as_bytes())
    }

    #[derive(Clone)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn logs_the_code_and_tool_and_nothing_else_the_worker_printed() {
        let buffer = Buffer(Arc::default());
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let answer = serde_json::json!({"schema": 1, "complete": false,
            "error": "unsupported_ext4_features", "tool": "dumpe2fs",
            "detail": "/home/private-name/secret"});
        tracing::subscriber::with_default(subscriber, || {
            Refusal::parse(answer.to_string().as_bytes())
                .unwrap()
                .into_error("run-copier");
        });
        let logged = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        assert!(
            logged.contains("the isolated disk copier refused"),
            "{logged}"
        );
        assert!(logged.contains("step=\"run-copier\""), "{logged}");
        assert!(
            logged.contains("code=\"unsupported_ext4_features\""),
            "{logged}"
        );
        assert!(logged.contains("tool=\"dumpe2fs\""), "{logged}");
        assert!(!logged.contains("private-name"), "{logged}");
    }

    #[test]
    fn reads_the_code_and_tool_of_a_refusal() {
        assert_eq!(
            parse(serde_json::json!({"schema": 1, "complete": false,
                "error": "unsupported_ext4_features", "tool": "dumpe2fs"})),
            Some(Refusal {
                code: "unsupported_ext4_features",
                tool: Some("dumpe2fs"),
            })
        );
        assert_eq!(
            parse(serde_json::json!({"schema": 1, "complete": false, "error": "root_required"})),
            Some(Refusal {
                code: "root_required",
                tool: None,
            })
        );
    }

    #[test]
    fn keeps_nothing_the_worker_chose_outside_the_vocabulary() {
        for odd in [
            serde_json::json!({"schema": 1, "complete": true, "error": "root_required"}),
            serde_json::json!({"schema": 2, "complete": false, "error": "root_required"}),
            serde_json::json!({"complete": false, "error": "root_required"}),
            serde_json::json!({"schema": 1, "complete": false}),
            serde_json::json!({"schema": 1, "complete": false, "error": 7}),
            serde_json::json!(["root_required"]),
        ] {
            assert_eq!(parse(odd.clone()), None, "not a refusal: {odd}");
        }
        assert_eq!(Refusal::parse(b"not json"), None);
        for code in [
            "",
            "/home/user/secret",
            "Root_required",
            "made_up_but_well_formed",
        ] {
            assert_eq!(
                parse(serde_json::json!({"schema": 1, "complete": false,
                    "error": code, "tool": "rm -rf /"})),
                Some(Refusal {
                    code: "other",
                    tool: Some("other"),
                }),
                "{code}"
            );
        }
    }

    #[test]
    fn tells_a_damaged_file_system_from_an_unsupported_disk() {
        let error = |code: &'static str| Refusal { code, tool: None }.into_error("run-copier");
        for code in DAMAGED {
            assert!(export_found_damaged_disk(&error(code)), "{code}");
        }
        for code in [
            "unsupported_ext4_features",
            "source_filesystem_not_clean",
            "source_check_failed",
            "source_recovery_failed",
            "source_recovery_incomplete",
            "source_recovery_no_room",
            "source_recovery_unavailable",
            "filesystem_tool_failed",
            "other",
        ] {
            assert!(!export_found_damaged_disk(&error(code)), "{code}");
        }
        assert!(!export_found_damaged_disk(&InstanceError::Busy(
            "stop Linux"
        )));
        assert!(matches!(
            error("unsupported_ext4_features"),
            InstanceError::GuestCommand { detail, .. } if detail == "unsupported_ext4_features"
        ));
    }
}
