//! The Windows hand-over, as text: the setup program's command line and the PowerShell helper
//! that waits for it and opens the app again (`windows_helper.ps1`).

use std::ffi::OsStr;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::Language;

const HELPER: &str = include_str!("windows_helper.ps1");
/// How long the helper waits for the setup program before it opens the app anyway.
pub(crate) const WAIT_MINUTES: u32 = 30;

/// What the helper needs to know, all of it fixed before the app quits.
pub(crate) struct Helper<'a> {
    pub(crate) records: &'a Path,
    pub(crate) app: &'a Path,
    pub(crate) status: &'a Path,
    pub(crate) attempt: &'a str,
    pub(crate) version: &'a str,
    pub(crate) installer: u32,
}

/// The setup program's arguments: its update mode, in the app's language, for this attempt.
pub(crate) fn installer_parameters(language: Language, attempt: &str) -> String {
    format!(
        "/UPDATE /LANG={} /ATTEMPT={attempt}",
        windows_language_id(language)
    )
}

/// The installer's languages by Windows language identifier.
fn windows_language_id(language: Language) -> u16 {
    match language {
        Language::En => 1033,
        Language::ZhTw => 1028,
        Language::ZhCn => 2052,
        Language::Ja => 1041,
    }
}

/// An attempt's name: lowercase hexadecimal, unique enough among one person's updates.
pub(crate) fn attempt_id(nanos: u128, process: u32) -> String {
    format!("{:x}{process:08x}", nanos & u128::from(u64::MAX))
}

/// The helper with its values in front, as PowerShell literals.
pub(crate) fn helper_script(helper: &Helper<'_>) -> String {
    format!(
        "$Records = {records}\n$App = {app}\n$Status = {status}\n$Attempt = {attempt}\n\
         $Version = {version}\n$InstallerPid = {installer}\n$WaitMinutes = {WAIT_MINUTES}\n{HELPER}",
        records = quoted(&helper.records.to_string_lossy()),
        app = quoted(&helper.app.to_string_lossy()),
        status = quoted(&helper.status.to_string_lossy()),
        attempt = quoted(helper.attempt),
        version = quoted(helper.version),
        installer = helper.installer,
    )
}

/// Whether the helper keeps the app's variable `name`: all but PSModulePath. Started from
/// PowerShell 7, the app has PowerShell 7's, with which Windows PowerShell loads modules it can't
/// use; without it, Windows PowerShell builds its own from the registry.
pub(crate) fn is_helper_variable(name: &OsStr) -> bool {
    !name.eq_ignore_ascii_case("PSModulePath")
}

/// `-EncodedCommand`'s form: UTF-16LE in base64, so no quoting can break the script.
pub(crate) fn encoded(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    STANDARD.encode(bytes)
}

/// A PowerShell single-quoted string: nothing inside is expanded. PowerShell ends such a string
/// at any of the single quotation marks it knows, typographic ones included (as in O’Brien), and
/// reads each of them doubled as itself.
fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if is_single_quote(character) {
            quoted.push(character);
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

/// PowerShell's single quotation marks: ' and U+2018 to U+201B.
fn is_single_quote(character: char) -> bool {
    matches!(character, '\'' | '\u{2018}'..='\u{201b}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper() -> String {
        helper_script(&Helper {
            records: Path::new(r"C:\Users\O'Brien\AppData\Local\dev.zoe.claude-manager\app-update"),
            app: Path::new(r"D:\Claude Manager\claude-manager.exe"),
            status: Path::new(r"D:\Claude Manager\installer\update-status.txt"),
            attempt: "18a2b3c4d5e6f70800001f40",
            version: "0.1.32",
            installer: 4242,
        })
    }

    #[test]
    fn the_setup_program_updates_in_the_apps_language() {
        assert_eq!(
            installer_parameters(Language::ZhTw, "abc123"),
            "/UPDATE /LANG=1028 /ATTEMPT=abc123"
        );
        assert_eq!(
            installer_parameters(Language::ZhCn, "abc123"),
            "/UPDATE /LANG=2052 /ATTEMPT=abc123"
        );
        assert!(installer_parameters(Language::En, "a").contains("/LANG=1033"));
        assert!(installer_parameters(Language::Ja, "a").contains("/LANG=1041"));
    }

    #[test]
    fn attempts_are_short_lowercase_hexadecimal() {
        let attempt = attempt_id(u128::MAX, 0x1f40);
        assert!(attempt.len() <= 32, "{attempt}");
        assert!(
            attempt
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_ne!(attempt_id(1, 2), attempt_id(1, 3));
    }

    #[test]
    fn paths_reach_powershell_literally() {
        let script = helper();
        assert!(script.starts_with(
            "$Records = 'C:\\Users\\O''Brien\\AppData\\Local\\dev.zoe.claude-manager\\app-update'\n"
        ));
        assert!(script.contains("$App = 'D:\\Claude Manager\\claude-manager.exe'\n"));
        assert!(script.contains("$Status = 'D:\\Claude Manager\\installer\\update-status.txt'\n"));
        assert!(script.contains("$InstallerPid = 4242\n$WaitMinutes = 30\n"));
        assert!(script.ends_with(HELPER));
    }

    #[test]
    fn every_single_quotation_mark_powershell_knows_is_doubled() {
        assert_eq!(quoted("D:\\Claude Manager"), "'D:\\Claude Manager'");
        assert_eq!(quoted("O'Brien"), "'O''Brien'");
        assert_eq!(quoted("O\u{2019}Brien"), "'O\u{2019}\u{2019}Brien'");
        assert_eq!(
            quoted("\u{2018}a\u{201a}b\u{201b}"),
            "'\u{2018}\u{2018}a\u{201a}\u{201a}b\u{201b}\u{201b}'"
        );
        // Double quotation marks and $ mean nothing inside single quotes.
        assert_eq!(quoted("\u{201c}$x\""), "'\u{201c}$x\"'");
        let script = helper_script(&Helper {
            records: Path::new(
                "C:\\Users\\O\u{2019}Brien\\AppData\\Local\\dev.zoe.claude-manager\\app-update",
            ),
            app: Path::new("D:\\Claude Manager\\claude-manager.exe"),
            status: Path::new("D:\\Claude Manager\\installer\\update-status.txt"),
            attempt: "ab",
            version: "0.1.32",
            installer: 1,
        });
        assert!(script.starts_with("$Records = 'C:\\Users\\O\u{2019}\u{2019}Brien\\"));
    }

    #[test]
    fn the_helper_reopens_the_app_and_never_waits_without_end() {
        assert!(HELPER.contains("Start-Process -FilePath $App"));
        assert!(!HELPER.contains("RunAs"), "the helper must stay unelevated");
        assert!(HELPER.contains("$deadline"));
        assert!(HELPER.contains("Wait-Process -Id $InstallerPid -Timeout"));
        // The setup program replaces its record while the helper may be reading it.
        assert!(HELPER.contains("[IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete"));
    }

    #[test]
    fn the_helper_builds_its_own_module_path() {
        assert!(!is_helper_variable(OsStr::new("PSModulePath")));
        assert!(!is_helper_variable(OsStr::new("PSMODULEPATH")));
        assert!(is_helper_variable(OsStr::new("Path")));
        assert!(is_helper_variable(OsStr::new("SystemRoot")));
    }

    #[test]
    fn the_encoded_command_is_utf16_base64() {
        assert_eq!(encoded("ab"), "YQBiAA==");
        let script = helper();
        let decoded = STANDARD.decode(encoded(&script)).unwrap();
        let units: Vec<u16> = decoded
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), script);
        // The command line holds at most 32767 characters.
        assert!(encoded(&script).len() < 24_000);
    }
}
