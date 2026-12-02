//! The report run against a fake `agy` shell script, which records how it was started.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;

/// Roomy enough for a fake run on a busy machine (tests run in parallel); the slow report
/// test shortens the report's.
const SHORT: Limits = Limits {
    version: Duration::from_secs(10),
    version_output: 4 << 10,
    report: Duration::from_secs(10),
    report_output: 1 << 20,
};

/// Records each run in `$FAKE_LOG`; `--version` prints `$FAKE_VERSION`, the report prints
/// `$FAKE_REPORT`'s file, or misbehaves as `$FAKE_MODE` says. The stubs are called without a
/// web address, so a real `open` would only print its usage.
const FAKE: &str = r#"#!/bin/sh
log="$FAKE_LOG"
if [ "$1" = "--version" ]; then
  echo "version" >> "$log"
  printf '%s\n' "$FAKE_VERSION"
  exit 0
fi
{
  echo "report $*"
  echo "cwd=$PWD"
  echo "mode=$(ls -ld "$PWD" | cut -c1-10)"
  echo "path=$PATH"
  echo "browser=$BROWSER"
  echo "update=$AGY_CLI_DISABLE_AUTO_UPDATE"
  [ -c /dev/stdin ] && echo "stdin=device"
  echo "found=$(command -v open) $(command -v xdg-open)"
  open; echo "open=$?"
  xdg-open; echo "xdg=$?"
  "$BROWSER"; echo "browser_exit=$?"
} >> "$log" 2>&1
case "$FAKE_MODE" in
  flood) head -c 1100000 /dev/zero | tr '\000' 'x'; exit 0 ;;
  sleep) sleep 30 ;;
esac
cat "$FAKE_REPORT"
"#;

struct Fake {
    dir: tempfile::TempDir,
    program: PathBuf,
    computer: Arc<Computer>,
    versions: Mutex<AgyVersions>,
}

impl Fake {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("agy");
        fs::write(&program, FAKE).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.path().join("report.json"), super::example().to_string()).unwrap();
        let computer = Computer::fixed(
            Vec::new(),
            dir.path().join("pids"),
            dir.path().to_owned(),
            None,
        );
        Self {
            dir,
            program,
            computer,
            versions: Mutex::new(AgyVersions::default()),
        }
    }

    fn env(&self, version: &str, mode: &str) -> Vec<(String, String)> {
        let path = |name: &str| self.dir.path().join(name).to_str().unwrap().to_owned();
        vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("FAKE_LOG".to_owned(), path("log")),
            ("FAKE_REPORT".to_owned(), path("report.json")),
            ("FAKE_VERSION".to_owned(), version.to_owned()),
            ("FAKE_MODE".to_owned(), mode.to_owned()),
        ]
    }

    async fn read(&self, version: &str, mode: &str) -> Result<Snapshot, Failure> {
        self.read_with(version, mode, SHORT).await
    }

    async fn read_with(
        &self,
        version: &str,
        mode: &str,
        limits: Limits,
    ) -> Result<Snapshot, Failure> {
        let env = self.env(version, mode);
        read_within(&self.computer, &self.program, env, &self.versions, limits).await
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    fn runs(&self, kind: &str) -> usize {
        self.log()
            .lines()
            .filter(|line| line.split(' ').next() == Some(kind))
            .count()
    }

    fn logged(&self, key: &str) -> String {
        let prefix = format!("{key}=");
        self.log()
            .lines()
            .find_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
            .unwrap_or_default()
    }
}

#[tokio::test]
async fn the_report_runs_shut_in_and_reads_the_windows() {
    let fake = Fake::new();
    let before = Timestamp::now();
    let snapshot = fake.read("1.5.20", "").await.unwrap();
    assert_eq!(snapshot.source, TeamQuotaSource::AgentCommand);
    assert!(snapshot.observed_at >= before);
    assert_eq!(snapshot.windows.len(), 2);
    assert_eq!(
        fake.log().lines().find(|line| line.starts_with("report ")),
        Some("report -p /usage --output-format json --print-timeout 90s")
    );
    let browser = PathBuf::from(fake.logged("browser"));
    let folder = browser.parent().unwrap();
    assert!(folder.starts_with(std::env::temp_dir()), "{folder:?}");
    assert!(!folder.exists(), "its folder is removed afterwards");
    let cwd = PathBuf::from(fake.logged("cwd"));
    assert_eq!(cwd.file_name(), folder.file_name(), "it ran in that folder");
    assert_eq!(fake.logged("mode"), "drwx------");
    let folder = folder.to_str().unwrap();
    assert_eq!(browser.file_name(), Some("open".as_ref()));
    assert_eq!(fake.logged("path"), format!("{folder}:/usr/bin:/bin"));
    assert_eq!(fake.logged("update"), "true");
    assert_eq!(
        fake.logged("stdin"),
        "device",
        "standard input is /dev/null"
    );
    assert_eq!(
        fake.logged("found"),
        format!("{folder}/open {folder}/xdg-open")
    );
    assert_eq!(fake.logged("open"), "1");
    assert_eq!(fake.logged("xdg"), "1");
    assert_eq!(fake.logged("browser_exit"), "1");
}

#[tokio::test]
async fn the_version_is_asked_once_per_binary() {
    let fake = Fake::new();
    fake.read("1.5.20", "").await.unwrap();
    fake.read("1.5.20", "").await.unwrap();
    assert_eq!((fake.runs("version"), fake.runs("report")), (1, 2));
    fs::write(&fake.program, format!("{FAKE}# updated\n")).unwrap();
    fake.read("1.5.21", "").await.unwrap();
    assert_eq!(
        (fake.runs("version"), fake.runs("report")),
        (2, 3),
        "a changed binary is asked again"
    );
}

#[tokio::test]
async fn an_old_or_unreadable_version_never_runs_the_report() {
    let fake = Fake::new();
    assert_eq!(fake.read("1.0.0", "").await, Err(Failure::Failed));
    assert_eq!(fake.read("1.0.0", "").await, Err(Failure::Failed));
    assert_eq!((fake.runs("version"), fake.runs("report")), (1, 0), "kept");
    let fake = Fake::new();
    assert_eq!(fake.read("agy version 2", "").await, Err(Failure::Failed));
    assert_eq!(fake.read("agy version 2", "").await, Err(Failure::Failed));
    assert_eq!(
        (fake.runs("version"), fake.runs("report")),
        (2, 0),
        "asked again"
    );
}

#[tokio::test]
async fn a_report_too_long_or_too_slow_fails() {
    let fake = Fake::new();
    assert_eq!(fake.read("1.5.20", "flood").await, Err(Failure::Failed));
    let started = Instant::now();
    let slow = Limits {
        report: Duration::from_secs(1),
        ..SHORT
    };
    assert_eq!(
        fake.read_with("1.5.20", "sleep", slow).await,
        Err(Failure::Failed)
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(fake.runs("report"), 2);
}

#[tokio::test]
async fn a_missing_binary_is_missing() {
    let fake = Fake::new();
    let versions = Mutex::new(AgyVersions::default());
    for program in [fake.dir.path().join("nothing"), PathBuf::from("agy")] {
        let read = read_within(
            &fake.computer,
            &program,
            fake.env("1.5.20", ""),
            &versions,
            SHORT,
        )
        .await;
        assert_eq!(read, Err(Failure::Missing), "{program:?}");
    }
}

/// What a run's program starts and leaves holding its output open neither keeps the run
/// waiting nor outlives it.
#[tokio::test]
async fn a_run_ends_with_its_program_and_takes_its_group_along() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("program");
    let pid_file = folder.path().join("pid");
    let script = format!(
        "#!/bin/sh\nsleep 30 &\necho $! > '{}'\necho printed\n",
        pid_file.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let computer = Computer::fixed(
        Vec::new(),
        folder.path().join("pids"),
        folder.path().to_owned(),
        None,
    );
    let started = Instant::now();
    let printed = computer
        .run(Run {
            program: &program,
            args: &[],
            env: vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())],
            cwd: folder.path(),
            limit: Duration::from_secs(20),
            max_stdout: 1024,
        })
        .await
        .unwrap();
    assert_eq!(printed.stdout, b"printed\n");
    assert!(started.elapsed() < Duration::from_secs(10));
    let pid: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok() {
        assert!(Instant::now() < deadline, "sleep {pid} outlived the run");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
