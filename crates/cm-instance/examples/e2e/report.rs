//! Results on stdout and appended to `$CM_HOME/e2e-report.txt`.

use std::io::Write;
use std::path::PathBuf;

pub struct Report {
    file: PathBuf,
    passed: usize,
    failed: Vec<String>,
}

impl Report {
    pub fn new(file: PathBuf, title: &str) -> Self {
        let report = Self {
            file,
            passed: 0,
            failed: Vec::new(),
        };
        let stamp = std::process::Command::new("date")
            .arg("+%Y-%m-%d %H:%M:%S")
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default();
        report.write(&format!("\n=== {title} ({stamp}) ==="));
        report
    }

    pub fn check(&mut self, name: &str, is_pass: bool, detail: impl AsRef<str>) {
        let verdict = if is_pass { "PASS" } else { "FAIL" };
        if is_pass {
            self.passed += 1;
        } else {
            self.failed.push(name.to_owned());
        }
        self.write(&format!("{verdict} {name}: {}", detail.as_ref()));
    }

    /// A measurement or observation without a verdict.
    pub fn note(&mut self, name: &str, detail: impl AsRef<str>) {
        self.write(&format!("INFO {name}: {}", detail.as_ref()));
    }

    pub fn finish(&self) -> bool {
        self.write(&format!(
            "--- {} passed, {} failed {:?}",
            self.passed,
            self.failed.len(),
            self.failed
        ));
        self.failed.is_empty()
    }

    fn write(&self, line: &str) {
        println!("{line}");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}
