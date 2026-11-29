//! The operating system's own crash reports for this fixture's core. Only macOS keeps
//! them for a product core (Windows product cores run without a crash handler), so on
//! Windows the DevTools crash events and the report completeness check stand alone.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const REPORT_LIMIT: u64 = 4 * 1024 * 1024;

pub(super) struct Reports {
    directory: Option<PathBuf>,
    core: PathBuf,
    before: BTreeSet<String>,
}

/// Lists the reports present before the run, so only new ones count.
pub(super) fn snapshot(core: &Path) -> Reports {
    let directory = report_directory();
    let before = directory.as_deref().map(names).unwrap_or_default();
    Reports {
        directory,
        core: core.to_owned(),
        before,
    }
}

impl Reports {
    /// New reports from processes of this core, and new ones from other Chromium cores.
    pub(super) fn new_reports(&self) -> Value {
        let Some(directory) = &self.directory else {
            return json!({"available":false,"reason":"no operating system crash reports for this platform's product core"});
        };
        let mut ours = Vec::new();
        let mut others = Vec::new();
        for name in names(directory).difference(&self.before) {
            let path = directory.join(name);
            match read_bounded(&path) {
                Some(contents) if mentions(&contents, &self.core) => {
                    ours.push(json!({"path":path,"name":name}));
                }
                _ => others.push(name.clone()),
            }
        }
        json!({"available":true,"directory":directory,"fixture_core_reports":ours,"other_chromium_reports":others})
    }
}

fn report_directory() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let directory = cm_platform::user_home_dir()
        .ok()?
        .join("Library/Logs/DiagnosticReports");
    directory.is_dir().then_some(directory)
}

fn names(directory: &Path) -> BTreeSet<String> {
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_candidate(name))
        .take(4096)
        .collect()
}

fn is_candidate(name: &str) -> bool {
    name.starts_with("Chromium") && name.ends_with(".ips")
}

fn read_bounded(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(REPORT_LIMIT).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reports name the crashed executable's full path, JSON escaped or not.
fn mentions(contents: &str, core: &Path) -> bool {
    let core = core.to_string_lossy();
    !core.is_empty()
        && (contents.contains(core.as_ref()) || contents.contains(&core.replace('/', "\\/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chromium_reports_are_candidates() {
        assert!(is_candidate(
            "Chromium Helper (Renderer)-2026-11-18-101010.ips"
        ));
        assert!(is_candidate("Chromium-2026-11-18-101010.ips"));
        assert!(!is_candidate(
            "Chromium Helper (Renderer)-2026-11-18.ips.tmp"
        ));
        assert!(!is_candidate("Safari-2026-11-18-101010.ips"));
    }

    #[test]
    fn reports_are_attributed_by_the_core_path() {
        let core = Path::new("/Users/test/Library/Caches/cmfp/Resources/browser");
        let plain = r#"{"procPath":"/Users/test/Library/Caches/cmfp/Resources/browser/Chromium.app/Contents/Frameworks/x"}"#;
        let escaped = r#"{"procPath":"\/Users\/test\/Library\/Caches\/cmfp\/Resources\/browser\/Chromium.app"}"#;
        let other = r#"{"procPath":"/Applications/Claude Manager.app/Contents/Resources/browser/Chromium.app"}"#;
        assert!(mentions(plain, core));
        assert!(mentions(escaped, core));
        assert!(!mentions(other, core));
    }

    #[test]
    fn only_reports_created_after_the_snapshot_are_new() {
        let directory = tempfile::tempdir().unwrap();
        let core = directory.path().join("core");
        std::fs::write(directory.path().join("Chromium-old.ips"), "old").unwrap();
        let mut reports = Reports {
            directory: Some(directory.path().to_owned()),
            core: core.clone(),
            before: names(directory.path()),
        };
        let path = format!("{{\"procPath\":\"{}/Chromium.app\"}}", core.display());
        std::fs::write(
            directory.path().join("Chromium Helper (Renderer)-new.ips"),
            path,
        )
        .unwrap();
        std::fs::write(directory.path().join("Chromium-other.ips"), "elsewhere").unwrap();
        let found = reports.new_reports();
        assert_eq!(found["fixture_core_reports"].as_array().unwrap().len(), 1);
        assert_eq!(
            found["other_chromium_reports"],
            json!(["Chromium-other.ips"])
        );
        reports.directory = None;
        assert_eq!(reports.new_reports()["available"], false);
    }
}
