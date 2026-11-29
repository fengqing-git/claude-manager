use base64::Engine;
use serde_json::{Value, json};

use crate::VmError;

const READ_LIMIT: usize = 16384;
const PREVIEW_LIMIT: usize = 4096;

pub(super) fn enabled(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("1"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Console {
    Uart,
    Virtio,
}

impl Console {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Uart => "cm-uart-log",
            Self::Virtio => "cm-hvc-log",
        }
    }

    pub(super) fn request(self, id: u64) -> Value {
        json!({
            "execute": "ringbuf-read",
            "arguments": {"device": self.name(), "size": READ_LIMIT, "format": "base64"},
            "id": id,
        })
    }
}

pub(super) fn request_console(value: &Value) -> Option<Console> {
    let object = value.as_object()?;
    if object.len() != 3
        || value.get("execute")?.as_str()? != "ringbuf-read"
        || value.get("id")?.as_u64()? == 0
    {
        return None;
    }
    let arguments = value.get("arguments")?.as_object()?;
    if arguments.len() != 3
        || arguments.get("size")?.as_u64()? != READ_LIMIT as u64
        || arguments.get("format")?.as_str()? != "base64"
    {
        return None;
    }
    match arguments.get("device")?.as_str()? {
        "cm-uart-log" => Some(Console::Uart),
        "cm-hvc-log" => Some(Console::Virtio),
        _ => None,
    }
}

pub(super) fn decode(value: Value) -> Result<Vec<u8>, VmError> {
    let encoded = value
        .as_str()
        .filter(|encoded| encoded.len() <= READ_LIMIT.div_ceil(3) * 4)
        .ok_or_else(|| invalid("invalid boot console response length"))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| invalid("invalid boot console encoding"))?;
    if bytes.len() > READ_LIMIT {
        return Err(invalid("boot console response exceeds limit"));
    }
    Ok(bytes)
}

pub(super) fn preview(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut safe = String::new();
    let mut key_block = false;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let key_start = (lower.contains("begin") && lower.contains("key"))
            || lower.contains("putty-user-key-file");
        let key_end = lower.contains("end") && lower.contains("key");
        if key_start || key_block || key_end {
            if key_start || !key_block {
                safe.push_str("[redacted key material]\n");
            }
            key_block = !key_end;
            continue;
        }
        let secret = [
            "password",
            "passwd",
            "token",
            "secret",
            "private key",
            "ssh-rsa",
            "ssh-ed25519",
            "ecdsa-sha2-",
            "api_key",
            "api-key",
            "apikey",
            "authorization",
            "credential",
        ]
        .iter()
        .any(|word| lower.contains(word));
        let base64_material = line
            .split(|character: char| {
                !character.is_ascii_alphanumeric() && !"+/=".contains(character)
            })
            .any(|word| word.len() >= 48);
        if secret || base64_material {
            safe.push_str("[redacted diagnostic line]\n");
            continue;
        }
        if [
            "linux",
            "kernel",
            "cloud-init",
            "systemd",
            "uefi",
            "bdsdxe",
            "apt",
            "dpkg",
            "error",
            "fail",
            "panic",
        ]
        .iter()
        .any(|word| lower.contains(word))
        {
            safe.push_str(line);
            safe.push('\n');
        }
    }
    let mut tail = Vec::new();
    let mut length = 0;
    for byte in safe.bytes().rev().take(PREVIEW_LIMIT) {
        let escaped: String = std::ascii::escape_default(byte).map(char::from).collect();
        if length + escaped.len() > PREVIEW_LIMIT {
            break;
        }
        length += escaped.len();
        tail.push(escaped);
    }
    tail.into_iter().rev().collect()
}

fn invalid(message: &'static str) -> VmError {
    VmError::Protocol(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_diagnostics_require_the_exact_opt_in_value() {
        assert!(!enabled(None));
        for value in ["", "0", "true", "1 ", "01"] {
            assert!(!enabled(Some(std::ffi::OsStr::new(value))));
        }
        assert!(enabled(Some(std::ffi::OsStr::new("1"))));
    }

    #[test]
    fn only_fixed_readonly_console_requests_are_admitted() {
        for console in [Console::Uart, Console::Virtio] {
            let request = console.request(7);
            assert_eq!(request_console(&request), Some(console));
            for (key, value) in [
                ("device", json!("file:C:\\private")),
                ("size", json!(0)),
                ("size", json!(READ_LIMIT + 1)),
                ("format", json!("utf8")),
                ("data", json!("write")),
            ] {
                let mut changed = request.clone();
                changed["arguments"][key] = value;
                assert_eq!(request_console(&changed), None);
            }
            let mut changed = request.clone();
            changed["id"] = json!(0);
            assert_eq!(request_console(&changed), None);
            changed = request.clone();
            changed["execute"] = json!("ringbuf-write");
            assert_eq!(request_console(&changed), None);
            changed = request;
            changed["extra"] = json!(true);
            assert_eq!(request_console(&changed), None);
        }
    }

    #[test]
    fn console_decoding_enforces_encoded_and_decoded_limits() {
        let encode = |bytes: &[u8]| json!(base64::engine::general_purpose::STANDARD.encode(bytes));
        assert_eq!(decode(encode(&[1; READ_LIMIT])).unwrap().len(), READ_LIMIT);
        assert!(decode(encode(&[1; READ_LIMIT + 1])).is_err());
        assert!(decode(json!("%%%")).is_err());
        assert!(decode(json!({"data":"x"})).is_err());
    }

    #[test]
    fn console_preview_keeps_only_bounded_escaped_boot_diagnostics() {
        let mut bytes = b"ordinary guest text\nLinux early boot\n".to_vec();
        bytes.extend_from_slice("kernel: timestamp status stable\n".repeat(200).as_bytes());
        bytes.extend_from_slice(b"systemd: failed\r\nUEFI panic\x1b\0\xff\n");
        let text = preview(&bytes);
        assert!(!text.contains("ordinary guest text"));
        assert!(!text.contains("Linux early boot"));
        assert!(text.contains(r"UEFI panic\x1b\x00\xef\xbf\xbd"));
        assert!(!text.chars().any(char::is_control));
        assert!(text.len() <= PREVIEW_LIMIT);
        let escaped = preview(format!("kernel: {}\n", "\0".repeat(5000)).as_bytes());
        assert!(escaped.len() <= PREVIEW_LIMIT);
        assert!(escaped.ends_with(r"\x00\n"));
    }

    #[test]
    fn console_preview_redacts_keys_secrets_and_truncated_key_payloads() {
        let payload = "a".repeat(64);
        let bytes = format!(
            "Linux version safe\nkernel password=hunter2\ncloud-init token: abc\nsystemd secret=xyz\nssh-ed25519 AAAA user\n-----BEGIN PRIVATE KEY-----\n{payload}\nerror: key payload line\n-----END PRIVATE KEY-----\nkernel: \"{payload}\"\n{payload}\nUEFI: boot failed\n"
        );
        let text = preview(bytes.as_bytes());
        assert!(text.contains("Linux version safe"));
        assert!(text.contains("UEFI: boot failed"));
        for private in [
            "hunter2",
            "abc",
            "xyz",
            "AAAA",
            &payload,
            "key payload line",
        ] {
            assert!(!text.contains(private));
        }
        assert!(text.contains("[redacted"));
    }
}
