//! Building a plugin's folder: `cm-plugin pack <folder> --json --progress --out <dir> --lang
//! <language>`, the `cm-plugin` installed beside the daemon, in a process of its own with the
//! environment a terminal has (the login shell's on a Mac), so the developer's own Rust and
//! Node.js are found. Its events are handed on as they come; cancelling ends it with
//! everything it started.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use async_trait::async_trait;
use cm_model::Language;
use cm_proto::{DevProblem, DevSeverity};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use super::report::{Event, Report, cut};
use super::toolchain;
use crate::mcp::LoginEnvironment;

/// The program's name beside the daemon.
const CM_PLUGIN: &str = if cfg!(windows) {
    "cm-plugin.exe"
} else {
    "cm-plugin"
};
/// The most of the report read.
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;
/// Lines of standard error that are no events, kept for when it ends without a report.
const KEPT_LINES: usize = 40;

/// One build to run.
#[derive(Debug, Clone)]
pub(crate) struct PackRequest {
    pub(crate) folder: PathBuf,
    /// An empty folder for what it makes.
    pub(crate) out: PathBuf,
    pub(crate) sdk: Option<PathBuf>,
    /// The app's language, which cm-plugin writes its findings in where it can.
    pub(crate) language: Language,
}

/// How a build ended.
#[derive(Debug)]
pub(crate) enum PackEnd {
    Report(Box<Report>),
    /// It could not run, or ended without a report.
    Failed {
        problem: DevProblem,
        log: Option<String>,
    },
    Cancelled,
}

#[async_trait]
pub(crate) trait Packer: Send + Sync {
    async fn pack(
        &self,
        request: &PackRequest,
        events: &(dyn Fn(Event) + Send + Sync),
        cancel: &CancellationToken,
    ) -> PackEnd;
}

pub(crate) struct CmPlugin {
    environment: Arc<LoginEnvironment>,
}

impl CmPlugin {
    pub(crate) fn new(environment: Arc<LoginEnvironment>) -> Self {
        Self { environment }
    }
}

/// `cm-plugin` beside the running daemon, when it is there.
fn program() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.parent()?.join(CM_PLUGIN);
    program.is_file().then_some(program)
}

pub(crate) fn problem(code: &str, message: impl Into<String>) -> DevProblem {
    DevProblem {
        code: code.to_owned(),
        severity: DevSeverity::Error,
        message: message.into(),
        file: None,
        line: None,
        column: None,
    }
}

#[async_trait]
impl Packer for CmPlugin {
    async fn pack(
        &self,
        request: &PackRequest,
        events: &(dyn Fn(Event) + Send + Sync),
        cancel: &CancellationToken,
    ) -> PackEnd {
        let Some(program) = program() else {
            return PackEnd::Failed {
                problem: problem(
                    "cm_plugin_missing",
                    "cm-plugin is not installed with the app",
                ),
                log: None,
            };
        };
        let environment = self.environment.get().await;
        let environment = toolchain::completed(
            environment
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        );
        let pairs: Vec<(&String, &String)> = environment
            .iter()
            .map(|(name, value)| (name, value))
            .collect();
        run(&program, request, &pairs, events, cancel).await
    }
}

/// Runs `program` as `cm-plugin` with exactly `environment`.
pub(crate) async fn run(
    program: &Path,
    request: &PackRequest,
    environment: &[(&String, &String)],
    events: &(dyn Fn(Event) + Send + Sync),
    cancel: &CancellationToken,
) -> PackEnd {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("pack")
        .arg(&request.folder)
        .arg("--json")
        .arg("--progress")
        .arg("--out")
        .arg(&request.out)
        .arg("--lang")
        .arg(request.language.as_str());
    if let Some(sdk) = &request.sdk {
        command.arg("--sdk").arg(sdk);
    }
    command
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .current_dir(&request.out)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match cm_platform::spawn_child(&mut command) {
        Ok(child) => child,
        Err(error) => {
            return PackEnd::Failed {
                problem: problem(
                    "cm_plugin_missing",
                    format!("cm-plugin could not start: {error}"),
                ),
                log: None,
            };
        }
    };
    let mut started = Started::new(child.id());
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return PackEnd::Failed {
            problem: problem("cm_plugin_failed", "cm-plugin's output can't be read"),
            log: None,
        };
    };
    let folder = request.folder.clone();
    let reading_events = async {
        let mut lines = BufReader::new(stderr).lines();
        let mut kept = std::collections::VecDeque::new();
        while let Ok(Some(line)) = lines.next_line().await {
            match Event::parse(&line, &folder) {
                Some(event) => events(event),
                None => {
                    if kept.len() == KEPT_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(cut(&line, 1000));
                }
            }
        }
        kept.into_iter().collect::<Vec<_>>().join("\n")
    };
    let reading_report = async {
        let mut text = String::new();
        let _ = stdout
            .take(MAX_REPORT_BYTES)
            .read_to_string(&mut text)
            .await;
        text
    };
    let looking = async {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            started.look();
        }
    };
    let ran = async { tokio::join!(reading_events, reading_report, child.wait()) };
    let (rest, report, status) = tokio::select! {
        biased;
        () = cancel.cancelled() => {
            drop(started);
            return PackEnd::Cancelled;
        }
        () = looking => unreachable!("looking never ends"),
        ran = ran => ran,
    };
    drop(started);
    if let Some(report) = Report::parse(&report) {
        return PackEnd::Report(Box::new(report));
    }
    let status = status.map_or_else(|error| error.to_string(), |status| status.to_string());
    PackEnd::Failed {
        problem: problem(
            "cm_plugin_failed",
            format!("cm-plugin ended without a report ({status})"),
        ),
        log: (!rest.is_empty()).then_some(rest),
    }
}

/// Everything the build started, ended with it however it ends: what moved to a group of its
/// own too, which ending its group does not reach.
struct Started {
    pid: Option<u32>,
    #[cfg(unix)]
    tree: cm_platform::ProcessTree,
}

impl Started {
    fn new(pid: Option<u32>) -> Self {
        Self {
            pid,
            #[cfg(unix)]
            tree: pid.map(cm_platform::ProcessTree::of).unwrap_or_default(),
        }
    }

    fn look(&mut self) {
        #[cfg(unix)]
        self.tree.follow();
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            self.tree.kill();
            if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(pid),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
        }
        #[cfg(windows)]
        if let Some(pid) = self.pid {
            cm_platform::terminate_child_job(pid);
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    use cm_proto::DevBuildStep;

    use super::*;
    use crate::plugins::dev::report::Outcome;

    fn script(folder: &Path, body: &str) -> PathBuf {
        let path = folder.join("cm-plugin");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn request(folder: &Path) -> PackRequest {
        let out = folder.join("out");
        std::fs::create_dir_all(&out).unwrap();
        PackRequest {
            folder: folder.join("plugin"),
            out,
            sdk: Some(folder.join("sdk")),
            language: Language::ZhCn,
        }
    }

    #[tokio::test]
    async fn hands_on_events_and_reads_the_report() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(
            folder.path(),
            r#"echo "args: $*" > args.txt
echo '{"progress":1,"step":"check","event":"start"}' >&2
echo 'not an event' >&2
echo '{"progress":1,"step":"check","event":"end","ok":true,"ms":12}' >&2
echo "PATH=$PATH" > env.txt
echo '{"format":1,"outcome":"ok","problems":[],"artifacts":[]}'"#,
        );
        let request = request(folder.path());
        let seen = Mutex::new(Vec::new());
        let path = ("PATH".to_owned(), "/usr/bin:/bin:/opt/rust/bin".to_owned());
        let end = run(
            &program,
            &request,
            &[(&path.0, &path.1)],
            &|event| seen.lock().unwrap().push(event),
            &CancellationToken::new(),
        )
        .await;
        let PackEnd::Report(report) = end else {
            panic!("a report: {end:?}");
        };
        assert_eq!(report.outcome, Outcome::Ok);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                Event::Start(DevBuildStep::Check),
                Event::End {
                    step: DevBuildStep::Check,
                    ok: true,
                    millis: 12
                }
            ]
        );
        let args = std::fs::read_to_string(request.out.join("args.txt")).unwrap();
        assert!(args.contains("pack") && args.contains("--json") && args.contains("--progress"));
        assert!(args.contains("--sdk"), "{args}");
        assert!(
            args.contains("--lang zh-CN"),
            "in the app's language: {args}"
        );
        let env = std::fs::read_to_string(request.out.join("env.txt")).unwrap();
        assert_eq!(
            env.trim(),
            "PATH=/usr/bin:/bin:/opt/rust/bin",
            "only the environment given"
        );
    }

    #[tokio::test]
    async fn without_a_report_says_what_it_wrote() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(folder.path(), "echo 'panicked at main.rs' >&2\nexit 101");
        let end = run(
            &program,
            &request(folder.path()),
            &[],
            &|_| {},
            &CancellationToken::new(),
        )
        .await;
        let PackEnd::Failed { problem, log } = end else {
            panic!("failed: {end:?}");
        };
        assert_eq!(problem.code, "cm_plugin_failed");
        assert_eq!(log.as_deref(), Some("panicked at main.rs"));
    }

    #[tokio::test]
    async fn cancelling_ends_it_and_what_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(folder.path(), "sleep 30 &\necho $! > child.pid\nwait");
        let request = request(folder.path());
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let pid_file = request.out.join("child.pid");
        let watching = pid_file.clone();
        tokio::spawn(async move {
            for _ in 0..200 {
                if watching.exists() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            stop.cancel();
        });
        let end = run(&program, &request, &[], &|_| {}, &cancel).await;
        assert!(matches!(end, PackEnd::Cancelled), "{end:?}");
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut gone = false;
        for _ in 0..100 {
            if nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_err() {
                gone = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(gone, "what it started ended too");
    }
}
