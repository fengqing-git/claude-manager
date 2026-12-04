use base64::Engine;
use serde_json::{Value, json};

use crate::VmError;

const READ_LIMIT: usize = 16384;
const PREVIEW_LIMIT: usize = 4096;
/// The first kernel crash report leads the preview, so later output cannot push it out.
const CRASH_LIMIT: usize = 2048;
/// Lines of one crash report read after its first line.
const CRASH_LINES: usize = 80;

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
    let mut first_crash = String::new();
    let mut safe = String::new();
    let mut key_block = false;
    // Lines left in the crash report being read, and whether it is the first one.
    let mut crash: Option<(usize, bool)> = None;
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
        let message = kernel_message(line);
        if crash_start(message) {
            crash = Some((
                CRASH_LINES,
                crash.map_or(first_crash.is_empty(), |(_, first)| first),
            ));
        }
        let section = match crash {
            Some((_, true)) => &mut first_crash,
            _ => &mut safe,
        };
        let crash_kept = crash.is_some() && crash_line(message);
        if let Some((left, first)) = crash {
            crash = (left > 1 && !message.starts_with("---[ end ")).then_some((left - 1, first));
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
            section.push_str("[redacted diagnostic line]\n");
            continue;
        }
        if crash_kept
            || [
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
            let section = if crash_kept { section } else { &mut safe };
            section.push_str(line);
            section.push('\n');
        }
    }
    let mut head = String::new();
    for byte in first_crash.bytes() {
        let escaped: String = std::ascii::escape_default(byte).map(char::from).collect();
        if head.len() + escaped.len() > CRASH_LIMIT {
            break;
        }
        head.push_str(&escaped);
    }
    let mut tail = Vec::new();
    let mut length = head.len();
    for byte in safe.bytes().rev().take(PREVIEW_LIMIT) {
        let escaped: String = std::ascii::escape_default(byte).map(char::from).collect();
        if length + escaped.len() > PREVIEW_LIMIT {
            break;
        }
        length += escaped.len();
        tail.push(escaped);
    }
    head + &tail.into_iter().rev().collect::<String>()
}

/// A console line without the kernel's `[    1.234567]` time stamp and surrounding blanks.
fn kernel_message(line: &str) -> &str {
    let line = line.trim();
    line.strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .filter(|(stamp, _)| {
            stamp
                .trim()
                .chars()
                .all(|character| character.is_ascii_digit() || character == '.')
        })
        .map_or(line, |(_, message)| message.trim())
}

/// The first line of a kernel crash report: `die()` prints `<what>: <code> [#<n>]`.
fn crash_start(message: &str) -> bool {
    let die = message.split_once(" [#").is_some_and(|(before, after)| {
        after.starts_with(|character: char| character.is_ascii_digit())
            && before.rsplit_once(": ").is_some_and(|(_, code)| {
                code.len() == 4 && code.chars().all(|character| character.is_ascii_hexdigit())
            })
    });
    die || ["BUG: ", "kernel BUG at ", "Kernel panic - not syncing"]
        .iter()
        .any(|start| message.starts_with(start))
}

/// What a crash report needs to say where it stopped; register and code dumps are left out.
fn crash_line(message: &str) -> bool {
    crash_start(message)
        || [
            "CPU: ",
            "Hardware name:",
            "RIP:",
            "Call Trace:",
            "Modules linked in:",
            "---[ end ",
        ]
        .iter()
        .any(|start| message.starts_with(start))
        || call_frame(message)
        || stack_marker(message)
}

/// `[? ]symbol+0x1a/0x30[ [module]]`.
fn call_frame(message: &str) -> bool {
    let message = message.strip_prefix("? ").unwrap_or(message);
    let (frame, module) = message.split_once(' ').unwrap_or((message, ""));
    let module = module.is_empty()
        || module
            .strip_prefix('[')
            .and_then(|name| name.strip_suffix(']'))
            .is_some_and(|name| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '_')
            });
    let hex = |value: &str| {
        value.strip_prefix("0x").is_some_and(|digits| {
            !digits.is_empty()
                && digits
                    .chars()
                    .all(|character| character.is_ascii_hexdigit())
        })
    };
    module
        && frame.rsplit_once('+').is_some_and(|(symbol, place)| {
            !symbol.is_empty()
                && symbol
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "_.$".contains(character))
                && place
                    .split_once('/')
                    .is_some_and(|(offset, size)| hex(offset) && hex(size))
        })
}

/// `<TASK>`, `</IRQ>` and the like, which bracket a call trace's contexts.
fn stack_marker(message: &str) -> bool {
    message
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .map(|name| name.strip_prefix('/').unwrap_or(name))
        .is_some_and(|name| {
            !name.is_empty() && name.chars().all(|character| character.is_ascii_uppercase())
        })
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

    const OOPS: &str = "[    1.723763] Oops: divide error: 0000 [#1] PREEMPT SMP NOPTI\r
[    1.723990] CPU: 0 UID: 0 PID: 23 Comm: cpuhp/0 Not tainted 6.12.113+deb13-cloud-amd64 #1  Debian 6.12.113-1\r
[    1.724200] Hardware name: QEMU Standard PC (Q35 + ICH9, 2009), BIOS unknown 2/2/2022\r
[    1.724400] RIP: 0010:cpuid4_cache_lookup_regs+0x26d/0x380\r
[    1.724500] Code: 8b 44 24 04 25 00 3e 00 00 09 c6 89 74 24 04 c1 e0 0a <f7> f7 31 d2 f7 f1\r
[    1.724600] RSP: 0000:ffffb8c3400b7d50 EFLAGS: 00010246\r
[    1.724700] RAX: 0000000004000000 RBX: ffffb8c3400b7db8 RCX: 0000000000000400\r
[    1.724800] Call Trace:\r
[    1.724810]  <TASK>\r
[    1.724820]  ? die+0x36/0x90\r
[    1.724850]  ? exc_divide_error+0x3a/0x50\r
[    1.724870]  populate_cache_leaves+0x7e/0x1a0\r
[    1.724890]  cacheinfo_cpu_online+0x2a/0x1e0\r
[    1.724895]  hv_vmbus_init+0x1a/0x30 [hv_vmbus]\r
[    1.724910]  </TASK>\r
[    1.724920] Modules linked in:\r
[    1.724930] ---[ end trace 0000000000000000 ]---\r
[    1.725000] RIP: 0010:cpuid4_cache_lookup_regs+0x26d/0x380\r
";

    #[test]
    fn console_preview_leads_with_the_first_crash_report_without_registers() {
        let mut bytes = b"[    0.000000] Linux version 6.12.113+deb13-cloud-amd64\n".to_vec();
        bytes.extend_from_slice(OOPS.as_bytes());
        for index in 0..300 {
            bytes.extend_from_slice(format!("kernel: later line {index}\n").as_bytes());
        }
        let text = preview(&bytes);
        assert!(text.starts_with(r"[    1.723763] Oops: divide error: 0000 [#1]"));
        for kept in [
            "Comm: cpuhp/0",
            "Hardware name: QEMU Standard PC",
            "RIP: 0010:cpuid4_cache_lookup_regs+0x26d/0x380",
            "Call Trace:",
            "<TASK>",
            "? die+0x36/0x90",
            "cacheinfo_cpu_online+0x2a/0x1e0",
            "hv_vmbus_init+0x1a/0x30 [hv_vmbus]",
            "</TASK>",
            "Modules linked in:",
            "---[ end trace",
            "kernel: later line 299",
        ] {
            assert!(text.contains(kept), "{kept} is missing");
        }
        for dropped in [
            "Code:",
            "RSP:",
            "RAX:",
            "ffffb8c3400b7db8",
            "later line 0\\",
        ] {
            assert!(!text.contains(dropped), "{dropped} is kept");
        }
        assert_eq!(text.matches("RIP: 0010").count(), 1);
        assert!(text.len() <= PREVIEW_LIMIT);
        assert!(!text.chars().any(char::is_control));
    }

    #[test]
    fn console_preview_bounds_a_crash_report_by_lines_and_bytes() {
        let mut bytes = b"Oops: 0002 [#1] SMP\n".to_vec();
        for index in 0..1000 {
            bytes.extend_from_slice(format!("f{index}+0x1/0x2\n").as_bytes());
        }
        let text = preview(&bytes);
        assert!(text.contains(r"f78+0x1/0x2\n"));
        assert!(!text.contains("f79+0x1/0x2"));
        let mut long =
            b"BUG: kernel NULL pointer dereference, address: 0000000000000008\n".to_vec();
        for index in 0..70 {
            long.extend_from_slice(format!("{}{index}+0x1/0x2\n", "s_".repeat(20)).as_bytes());
        }
        let head = preview(&long);
        assert!(head.len() <= CRASH_LIMIT && head.len() > CRASH_LIMIT - 64);
        assert!(head.starts_with("BUG: kernel NULL pointer dereference"));
        long.extend_from_slice("kernel: tail line\n".repeat(400).as_bytes());
        let text = preview(&long);
        assert!(text.starts_with(&head));
        assert!(text.len() <= PREVIEW_LIMIT);
        assert!(text.ends_with(r"kernel: tail line\n"));
    }

    #[test]
    fn console_preview_keeps_later_crash_reports_in_order_and_redacted() {
        let bytes = format!(
            "{OOPS}systemd: started\ngeneral protection fault, probably for non-canonical address 0xdead: 0000 [#2] SMP\nCPU: 1 PID: 9 Comm: token=abc\nRAX: 0000000000000001\n ? later_frame+0x1/0x2\nKernel panic - not syncing: Fatal exception\n"
        );
        let text = preview(bytes.as_bytes());
        let first = text.find("Oops: divide error").unwrap_or(usize::MAX);
        let started = text.find("systemd: started").unwrap_or(usize::MAX);
        let second = text.find("general protection fault").unwrap_or(usize::MAX);
        assert!(first < started && started < second && second < text.len());
        assert!(text.contains("? later_frame+0x1/0x2"));
        assert!(text.contains("Kernel panic - not syncing"));
        assert!(text.contains("[redacted diagnostic line]"));
        assert!(!text.contains("abc"));
        assert!(!text.contains("RAX: 0000000000000001"));
    }

    #[test]
    fn crash_lines_are_recognized_strictly() {
        assert_eq!(
            kernel_message("[    1.724820]  ? die+0x36/0x90\r"),
            "? die+0x36/0x90"
        );
        assert_eq!(kernel_message("[redacted] text"), "[redacted] text");
        for start in [
            "Oops: divide error: 0000 [#1] PREEMPT SMP NOPTI",
            "divide error: 0000 [#1] SMP",
            "BUG: unable to handle page fault for address: ffffffffff600000",
            "kernel BUG at mm/slub.c:100!",
            "Kernel panic - not syncing: Attempted to kill init!",
        ] {
            assert!(crash_start(start), "{start}");
        }
        for other in [
            "error: 00000 [#1]",
            "error: 0000 [#x]",
            "systemd: BUG: no",
            "ok",
        ] {
            assert!(!crash_start(other), "{other}");
        }
        for frame in [
            "? die+0x36/0x90",
            "cpuid4_cache_lookup_regs+0x26d/0x380",
            "hv_vmbus_init+0x1a/0x30 [hv_vmbus]",
            "show_stack.cold+0x5/0x10",
        ] {
            assert!(call_frame(frame), "{frame}");
        }
        for other in [
            "RAX: 0000000004000000 RBX: ffffb8c3400b7db8",
            "Code: 8b 44 24 04",
            "die+0x36",
            "die+36/0x90",
            "die+0x36/0x90 [bad module]",
            "a b+0x1/0x2",
        ] {
            assert!(!call_frame(other), "{other}");
        }
        assert!(stack_marker("<TASK>") && stack_marker("</IRQ>"));
        assert!(!stack_marker("<>") && !stack_marker("<task>") && !stack_marker("TASK"));
    }
}
