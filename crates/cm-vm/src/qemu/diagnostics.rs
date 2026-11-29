use crate::VmError;

const PREVIEW_LIMIT: usize = 256;
const STDERR_LIMIT: usize = 4096;

pub(super) struct StderrCapture {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Default for StderrCapture {
    fn default() -> Self {
        Self {
            bytes: Vec::with_capacity(STDERR_LIMIT),
            truncated: false,
        }
    }
}

impl StderrCapture {
    pub(super) fn append(&mut self, bytes: &[u8]) {
        let remaining = STDERR_LIMIT - self.bytes.len();
        let retained = remaining.min(bytes.len());
        self.bytes.extend_from_slice(&bytes[..retained]);
        self.truncated |= retained != bytes.len();
    }
}

pub(super) fn startup_failure(
    error: VmError,
    stderr: &StderrCapture,
    exit: Option<Option<u32>>,
) -> VmError {
    let exit = match exit {
        Some(Some(code)) => format!("{code} (0x{code:08X})"),
        Some(None) => "unknown (broker channel closed)".into(),
        None => "not observed".into(),
    };
    VmError::StartFailed(format!(
        "{error}; QEMU exit={exit}; stderr preview ({} bytes, truncated={}): \"{}\"",
        stderr.bytes.len().min(PREVIEW_LIMIT),
        stderr.truncated || stderr.bytes.len() > PREVIEW_LIMIT,
        stderr_preview(&stderr.bytes),
    ))
}

pub(super) fn malformed_message(error: &serde_json::Error, bytes: &[u8], windows: bool) -> VmError {
    if !windows {
        return VmError::Protocol(error.to_string());
    }
    VmError::Protocol(format!(
        "{error}; QMP input preview ({} bytes, truncated={}): \"{}\"",
        bytes.len().min(PREVIEW_LIMIT),
        bytes.len() > PREVIEW_LIMIT,
        preview(bytes),
    ))
}

fn preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(PREVIEW_LIMIT)
        .flat_map(|byte| std::ascii::escape_default(*byte))
        .map(char::from)
        .collect()
}

fn stderr_preview(bytes: &[u8]) -> String {
    if bytes.len() <= PREVIEW_LIMIT {
        return preview(bytes);
    }
    let half = PREVIEW_LIMIT / 2;
    format!(
        "{} ... [omitted] ... {}",
        preview(&bytes[..half]),
        preview(&bytes[bytes.len() - half..]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn malformed_text(bytes: &[u8], windows: bool) -> String {
        let error = serde_json::from_slice::<Value>(bytes).unwrap_err();
        let VmError::Protocol(message) = malformed_message(&error, bytes, windows) else {
            panic!("malformed JSON must remain a protocol error");
        };
        message
    }

    #[test]
    fn windows_parse_failures_escape_control_characters_and_non_utf8() {
        let message = malformed_text(b"QEMU\r\n\t\x1b\0\xff", true);
        assert!(message.contains(r"QEMU\r\n\t\x1b\x00\xff"));
        assert!(message.contains("truncated=false"));
        assert!(!message.chars().any(char::is_control));
    }

    #[test]
    fn windows_parse_failure_previews_stop_at_256_input_bytes() {
        let mut bytes = vec![b'x'; 256];
        bytes.extend_from_slice(b"unshown tail\n");
        let message = malformed_text(&bytes, true);
        assert!(message.ends_with(&format!("\"{}\"", "x".repeat(256))));
        assert!(message.contains("256 bytes, truncated=true"));
        assert!(!message.contains("unshown tail"));
    }

    #[test]
    fn disabling_windows_preview_keeps_the_original_message() {
        let bytes = b"not QMP\n";
        let original = serde_json::from_slice::<Value>(bytes)
            .unwrap_err()
            .to_string();
        assert_eq!(malformed_text(bytes, false), original);
    }

    #[test]
    fn stderr_capture_keeps_chunk_order_with_bounded_storage() {
        let mut stderr = StderrCapture::default();
        stderr.append(b"first\n");
        stderr.append(&vec![b'x'; STDERR_LIMIT]);
        stderr.append(b"unretained tail");
        assert_eq!(stderr.bytes.len(), STDERR_LIMIT);
        assert!(stderr.bytes.starts_with(b"first\n"));
        assert!(stderr.bytes[6..].iter().all(|byte| *byte == b'x'));
        assert!(stderr.truncated);
    }

    #[test]
    fn startup_failure_preserves_the_error_and_escapes_stderr() {
        let mut stderr = StderrCapture::default();
        stderr.append(b"QEMU\r\n\t\x1b\0\xff");
        let error = startup_failure(
            VmError::Timeout {
                operation: "QMP greeting",
                timeout: std::time::Duration::from_secs(10),
            },
            &stderr,
            Some(Some(0xc000_0005)),
        )
        .to_string();
        assert!(error.contains("did not answer QMP greeting within 10s"));
        assert!(error.contains("QEMU exit=3221225477 (0xC0000005)"));
        assert!(error.contains(r"QEMU\r\n\t\x1b\x00\xff"));
        assert!(error.contains("truncated=false"));
        assert!(!error.chars().any(char::is_control));
    }

    #[test]
    fn startup_preview_is_bounded_and_does_not_infer_process_liveness() {
        let mut stderr = StderrCapture::default();
        stderr.append(&[b'x'; PREVIEW_LIMIT / 2]);
        stderr.append(b"unshown middle");
        stderr.append(&[b'y'; PREVIEW_LIMIT / 2]);
        let error = startup_failure(VmError::ChannelClosed, &stderr, None).to_string();
        assert!(error.contains("QEMU exit=not observed"));
        assert!(error.contains("256 bytes, truncated=true"));
        assert!(error.ends_with(&format!(
            "\"{} ... [omitted] ... {}\"",
            "x".repeat(PREVIEW_LIMIT / 2),
            "y".repeat(PREVIEW_LIMIT / 2),
        )));
        assert!(!error.contains("unshown middle"));
        let closed = startup_failure(VmError::ChannelClosed, &stderr, Some(None)).to_string();
        assert!(closed.contains("QEMU exit=unknown (broker channel closed)"));
    }

    #[test]
    fn long_startup_paths_keep_the_final_access_denied_reason() {
        let mut stderr = StderrCapture::default();
        stderr.append(b"cm-sandbox.exe: -drive file=D:\\");
        stderr.append("long-directory\\".repeat(40).as_bytes());
        stderr.append(b"uefi-vars.fd: Could not open file: Access is denied.\r\n");
        let error = startup_failure(VmError::ChannelClosed, &stderr, Some(Some(1))).to_string();
        assert!(error.contains("cm-sandbox.exe: -drive file="));
        assert!(error.contains(" ... [omitted] ... "));
        assert!(error.ends_with("uefi-vars.fd: Could not open file: Access is denied.\\r\\n\""));
        assert!(error.contains("256 bytes, truncated=true"));
        assert!(!error.chars().any(char::is_control));
    }

    #[test]
    fn complete_startup_previews_do_not_add_an_omission_marker() {
        let bytes = [b'x'; PREVIEW_LIMIT];
        assert_eq!(stderr_preview(&bytes), "x".repeat(PREVIEW_LIMIT));
        assert_eq!(stderr_preview(b"a\n\xff"), "a\\n\\xff");
    }
}
