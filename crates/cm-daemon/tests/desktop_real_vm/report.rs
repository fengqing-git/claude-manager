//! What a run saw, on stdout and in a file, each line stamped with the time since it began.

use std::fmt::Display;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Report {
    started: Instant,
    path: PathBuf,
    file: Mutex<File>,
    failures: Mutex<Vec<String>>,
}

impl Report {
    pub fn create(path: &Path, title: &str) -> Self {
        let file = File::create(path).unwrap();
        let report = Self {
            started: Instant::now(),
            path: path.to_owned(),
            file: Mutex::new(file),
            failures: Mutex::new(Vec::new()),
        };
        report.line(format!(
            "{title}, {}",
            jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S %Z")
        ));
        report
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn line(&self, text: impl Display) {
        let line = format!("[{:>8.1} s] {text}", self.started.elapsed().as_secs_f64());
        println!("{line}");
        let mut file = self.file.lock().unwrap();
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }

    /// Records a check; the run fails at the end if any did.
    pub fn check(&self, name: &str, passed: bool, detail: impl Display) -> bool {
        let verdict = if passed { "PASS" } else { "FAIL" };
        self.line(format!("{verdict} {name}: {detail}"));
        if !passed {
            self.failures.lock().unwrap().push(name.to_owned());
        }
        passed
    }

    /// Panics naming the failed checks, if any.
    pub fn finish(&self) {
        let failures = self.failures.lock().unwrap().clone();
        if failures.is_empty() {
            self.line(format!(
                "all checks passed; report in {}",
                self.path.display()
            ));
        } else {
            self.line(format!(
                "{} checks failed: {}",
                failures.len(),
                failures.join(", ")
            ));
            panic!("failed: {}", failures.join(", "));
        }
    }
}

/// Bytes per second as KB/s or MB/s.
pub fn rate(bytes: u64, over: Duration) -> String {
    let seconds = over.as_secs_f64();
    if seconds <= 0.0 {
        return "n/a".to_owned();
    }
    let per_second = bytes as f64 / seconds;
    if per_second >= 1_000_000.0 {
        format!("{:.2} MB/s", per_second / 1_000_000.0)
    } else {
        format!("{:.0} KB/s", per_second / 1_000.0)
    }
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}
