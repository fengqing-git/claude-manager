//! Crash reports the system wrote about Claude Manager's own programs, and raw crash dumps.
//! A report must name this app's install or data folder, so another app's crash with a
//! similar program name (the person's own Chromium, say) is never picked up.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use cm_platform::Paths;
use cm_proto::FeedbackItemKind;

use super::collect::{
    Account, Encoding, Keep, Source, folders, is_recent, listed, regular_file, safe_name,
};

const MAX_REPORTS: usize = 10;
const REPORT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DUMPS: usize = 3;
/// A dump cut short can't be read, so larger ones are left out rather than shortened.
const DUMP_BYTES: u64 = 16 * 1024 * 1024;
/// How much of a report is searched for this app's name.
const SNIFF_BYTES: u64 = 256 * 1024;

/// Programs of this app, longest first so `cm-daemon` wins over `cm`. QEMU runs as `cm-sandbox`;
/// releases before 0.1.39 ran it under its own names, whose reports may still be there.
const PROGRAMS: [&str; 11] = [
    "qemu-system-x86_64",
    "qemu-system-aarch64",
    "cm-browser-launcher",
    "cm-runtime-service",
    "Claude Manager",
    "claude-manager",
    "cm-vmhelper",
    "cm-sandbox",
    "cm-daemon",
    "Chromium",
    "xray",
];

/// Text crash reports from the last week, newest first.
pub(super) fn reports(home: &Path, now: SystemTime) -> Vec<Source> {
    let mut found = if cfg!(windows) {
        windows_reports(home, now)
    } else {
        mac_reports(home, now)
    };
    found.sort_by_key(|source| std::cmp::Reverse(source.modified));
    found.truncate(MAX_REPORTS);
    dedupe(found)
}

/// `~/Library/Logs/DiagnosticReports` (and `Retired`): `<program>-<time>.ips`.
fn mac_reports(home: &Path, now: SystemTime) -> Vec<Source> {
    let root = home.join("Library/Logs/DiagnosticReports");
    [root.clone(), root.join("Retired")]
        .iter()
        .flat_map(|dir| listed(dir))
        .filter(|(name, _, modified)| {
            (name.ends_with(".ips") || name.ends_with(".crash")) && is_recent(*modified, now)
        })
        .filter_map(|(name, path, modified)| {
            let process = program(&name)?;
            names_this_app(&path).then(|| Source {
                name: format!("crash/reports/{}", safe_name(&name)),
                kind: FeedbackItemKind::CrashReport,
                path,
                instance: None,
                process: Some(process.to_owned()),
                modified,
                keep: Keep::Head(REPORT_BYTES),
                encoding: Encoding::Utf8,
            })
        })
        .collect()
}

/// `%LOCALAPPDATA%\Microsoft\Windows\WER\Report{Archive,Queue}\AppCrash_<exe>_…\Report.wer`.
fn windows_reports(home: &Path, now: SystemTime) -> Vec<Source> {
    let root = home.join("AppData/Local/Microsoft/Windows/WER");
    ["ReportArchive", "ReportQueue"]
        .iter()
        .flat_map(|queue| folders(&root.join(queue)))
        .filter_map(|(folder, path)| {
            let rest = folder
                .strip_prefix("AppCrash_")
                .or_else(|| folder.strip_prefix("AppHang_"))?;
            let process = program(rest)?;
            let report = path.join("Report.wer");
            let modified = regular_file(&report)?.modified().ok()?;
            (is_recent(modified, now) && names_this_app(&report)).then(|| Source {
                name: format!("crash/reports/{}.wer", safe_name(&folder)),
                kind: FeedbackItemKind::CrashReport,
                path: report,
                instance: None,
                process: Some(process.to_owned()),
                modified,
                keep: Keep::Head(REPORT_BYTES),
                encoding: Encoding::Utf16,
            })
        })
        .collect()
}

/// Raw dumps: Chromium's own (an account browser keeps them in its profile) and, on Windows,
/// the dumps Windows writes for this app's programs when local dumps are turned on.
pub(super) fn dumps(
    paths: &Paths,
    home: &Path,
    accounts: &[Account],
    now: SystemTime,
) -> Vec<Source> {
    let mut found: Vec<Source> = accounts
        .iter()
        .flat_map(|account| {
            let crashpad = paths.instance_dir(account.id).join("browser/Crashpad");
            ["completed", "pending"].into_iter().flat_map(move |queue| {
                listed(&crashpad.join(queue))
                    .into_iter()
                    .map(move |entry| (account, entry))
            })
        })
        .filter(|(_, (name, _, _))| name.ends_with(".dmp"))
        .map(|(account, (name, path, modified))| Source {
            name: format!(
                "crash/dumps/claude{}-{}",
                account.slot.get(),
                safe_name(&name)
            ),
            kind: FeedbackItemKind::CrashDump,
            path,
            instance: Some(account.id),
            process: Some("Chromium".to_owned()),
            modified,
            keep: Keep::Whole(DUMP_BYTES),
            encoding: Encoding::Binary,
        })
        .collect();
    if cfg!(windows) {
        found.extend(
            listed(&home.join("AppData/Local/CrashDumps"))
                .into_iter()
                .filter(|(name, _, _)| name.ends_with(".dmp"))
                // The person's own Chrome writes `chrome.exe.<pid>.dmp` here too.
                .filter_map(|(name, path, modified)| {
                    let process = program(&name).filter(|process| *process != "Chromium")?;
                    Some(Source {
                        name: format!("crash/dumps/{}", safe_name(&name)),
                        kind: FeedbackItemKind::CrashDump,
                        path,
                        instance: None,
                        process: Some(process.to_owned()),
                        modified,
                        keep: Keep::Whole(DUMP_BYTES),
                        encoding: Encoding::Binary,
                    })
                }),
        );
    }
    found.retain(|source| {
        is_recent(source.modified, now)
            && regular_file(&source.path).is_some_and(|metadata| metadata.len() <= DUMP_BYTES)
    });
    found.sort_by_key(|source| std::cmp::Reverse(source.modified));
    found.truncate(MAX_DUMPS);
    dedupe(found)
}

/// The program a report or dump file is about, from the start of its name.
fn program(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("chrome.exe") {
        return Some("Chromium");
    }
    PROGRAMS.iter().copied().find(|program| {
        lower
            .strip_prefix(&program.to_ascii_lowercase())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_', '.', ' ']))
    })
}

/// Whether a report mentions this app's install or data folder.
fn names_this_app(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(SNIFF_BYTES).read_to_end(&mut bytes).is_err() {
        return false;
    }
    // Report.wer is UTF-16: look at every other byte as well.
    let narrow: Vec<u8> = bytes.iter().copied().filter(|byte| *byte != 0).collect();
    let text = String::from_utf8_lossy(&narrow).to_ascii_lowercase();
    text.contains("claude-manager") || text.contains("claude manager")
}

/// Two sources never share a name in the report.
fn dedupe(mut found: Vec<Source>) -> Vec<Source> {
    let mut seen = std::collections::BTreeSet::new();
    for source in &mut found {
        let mut name = source.name.clone();
        let mut counter = 2;
        while !seen.insert(name.clone()) {
            name = format!("{}-{counter}", source.name);
            counter += 1;
        }
        source.name = name;
    }
    found
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn programs_come_from_the_start_of_the_name() {
        assert_eq!(
            program("cm-daemon-2026-11-16-102233.ips"),
            Some("cm-daemon")
        );
        assert_eq!(
            program("Claude Manager-2026-11-16.ips"),
            Some("Claude Manager")
        );
        assert_eq!(
            program("Chromium Helper (Renderer)-2026-11-16.ips"),
            Some("Chromium")
        );
        assert_eq!(program("cm-daemon.exe_8c1d2e"), Some("cm-daemon"));
        assert_eq!(
            program("cm-sandbox-2026-11-19-101500.ips"),
            Some("cm-sandbox")
        );
        assert_eq!(program("cm-sandbox.exe_51a4699d"), Some("cm-sandbox"));
        assert_eq!(
            program("qemu-system-aarch64-2026-11-16.ips"),
            Some("qemu-system-aarch64")
        );
        assert_eq!(program("chrome.exe_3f2a"), Some("Chromium"));
        assert_eq!(program("Safari-2026-11-16.ips"), None);
        assert_eq!(program("cm-daemonic-2026.ips"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn mac_reports_must_name_this_app() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("Library/Logs/DiagnosticReports");
        fs::create_dir_all(dir.join("Retired")).unwrap();
        fs::write(
            dir.join("cm-daemon-2026-11-16-1.ips"),
            r#"{"procPath":"/Applications/Claude Manager.app/Contents/MacOS/cm-daemon"}"#,
        )
        .unwrap();
        fs::write(
            dir.join("Retired/Chromium-2026-11-16-2.ips"),
            r#"{"procPath":"/Users/x/Library/Application Support/dev.zoe.claude-manager/components/browser/Chromium.app"}"#,
        )
        .unwrap();
        fs::write(
            dir.join("Chromium-2026-11-16-3.ips"),
            r#"{"procPath":"/Applications/Chromium.app/Contents/MacOS/Chromium"}"#,
        )
        .unwrap();
        fs::write(dir.join("Safari-2026-11-16.ips"), "claude-manager").unwrap();
        let mut names: Vec<String> = reports(home.path(), SystemTime::now())
            .into_iter()
            .map(|source| source.name)
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "crash/reports/Chromium-2026-11-16-2.ips",
                "crash/reports/cm-daemon-2026-11-16-1.ips"
            ]
        );
    }

    #[test]
    fn browser_dumps_are_found_and_large_ones_left_out() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(cm_model::Profile::Dev, root.path().join("data"));
        let account = Account {
            id: cm_model::InstanceId::generate(),
            slot: cm_model::Slot::new(1).unwrap(),
        };
        let completed = paths
            .instance_dir(account.id)
            .join("browser/Crashpad/completed");
        fs::create_dir_all(&completed).unwrap();
        fs::write(completed.join("a1.dmp"), b"MDMP").unwrap();
        fs::write(completed.join("a1.meta"), b"meta").unwrap();
        let big = File::create(completed.join("big.dmp")).unwrap();
        big.set_len(DUMP_BYTES + 1).unwrap();
        let found = dumps(&paths, root.path(), &[account], SystemTime::now());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "crash/dumps/claude1-a1.dmp");
        assert_eq!(found[0].encoding, Encoding::Binary);
    }
}
