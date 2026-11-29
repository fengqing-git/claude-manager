//! The system OpenSSH and rsync, run with the bench key only: no user config, agent,
//! known_hosts or connection sharing.

// The bench runs system tools directly; it is not daemon code and holds no secrets.
#![allow(clippy::disallowed_methods)]

use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Target {
    pub address: SocketAddr,
    pub key: String,
}

impl Target {
    fn options(&self) -> Vec<String> {
        [
            "-F",
            "/dev/null",
            "-o",
            "BatchMode=yes",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "IdentityAgent=none",
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            "UserKnownHostsFile=/dev/null",
            "-o",
            "LogLevel=ERROR",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-i",
        ]
        .iter()
        .map(|option| (*option).to_owned())
        .chain([self.key.clone()])
        .collect()
    }

    fn host(&self) -> String {
        self.address.ip().to_string()
    }

    fn port(&self) -> String {
        self.address.port().to_string()
    }

    /// `ssh … true`, a fresh connection each time.
    pub fn ssh(&self, command: &str) -> Duration {
        let mut run = Command::new("ssh");
        run.args(self.options())
            .args(["-p", &self.port(), &self.host(), command]);
        time(run)
    }

    pub fn scp_up(&self, local: &Path, remote: &Path, recursive: bool) -> Duration {
        let mut run = Command::new("scp");
        run.args(self.options()).args(["-P", &self.port()]);
        if recursive {
            run.arg("-r");
        }
        run.arg(local)
            .arg(format!("{}:{}", self.host(), remote.display()));
        time(run)
    }

    pub fn scp_down(&self, remote: &Path, local: &Path, recursive: bool) -> Duration {
        let mut run = Command::new("scp");
        run.args(self.options()).args(["-P", &self.port()]);
        if recursive {
            run.arg("-r");
        }
        run.arg(format!("{}:{}", self.host(), remote.display()))
            .arg(local);
        time(run)
    }

    pub fn sftp_batch(&self, batch: &str) -> Duration {
        let file = std::env::temp_dir().join(format!("cm-bench-sftp-{}", std::process::id()));
        std::fs::write(&file, batch).expect("write the sftp batch file");
        let mut run = Command::new("sftp");
        run.args(self.options())
            .args(["-P", &self.port(), "-b"])
            .arg(&file)
            .arg(self.host());
        let elapsed = time(run);
        let _ = std::fs::remove_file(file);
        elapsed
    }

    fn rsync_shell(&self) -> String {
        let mut shell = String::from("ssh");
        for option in self.options() {
            shell.push(' ');
            shell.push_str(&option);
        }
        shell.push_str(" -p ");
        shell.push_str(&self.port());
        shell
    }

    /// `rsync -a source/ host:destination/`.
    pub fn rsync_up(&self, local: &Path, remote: &Path) -> Duration {
        let mut run = Command::new("rsync");
        run.args(["-a", "-e", &self.rsync_shell()])
            .arg(format!("{}/", local.display()))
            .arg(format!("{}:{}/", self.host(), remote.display()));
        time(run)
    }

    pub fn rsync_down(&self, remote: &Path, local: &Path) -> Duration {
        let mut run = Command::new("rsync");
        run.args(["-a", "-e", &self.rsync_shell()])
            .arg(format!("{}:{}/", self.host(), remote.display()))
            .arg(format!("{}/", local.display()));
        time(run)
    }

    /// The cipher the system client negotiates by default.
    pub fn negotiated_cipher(&self) -> String {
        let output = Command::new("ssh")
            .args(self.options())
            .args(["-v", "-p", &self.port(), &self.host(), "true"])
            .stdin(Stdio::null())
            .output()
            .expect("run ssh -v");
        let text = String::from_utf8_lossy(&output.stderr);
        text.lines()
            .find_map(|line| line.split("server->client cipher: ").nth(1))
            .map(|rest| rest.split_whitespace().next().unwrap_or("?").to_owned())
            .unwrap_or_else(|| "?".to_owned())
    }
}

fn time(mut command: Command) -> Duration {
    command.stdin(Stdio::null()).stdout(Stdio::null());
    let started = Instant::now();
    let status = command.status().expect("start a system tool");
    let elapsed = started.elapsed();
    assert!(status.success(), "{command:?} failed: {status}");
    elapsed
}

pub fn version(tool: &str, flag: &str) -> String {
    Command::new(tool)
        .arg(flag)
        .output()
        .map(|output| {
            let text = if output.stdout.is_empty() {
                output.stderr
            } else {
                output.stdout
            };
            String::from_utf8_lossy(&text)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_owned()
        })
        .unwrap_or_default()
}

pub fn sysctl(name: &str) -> String {
    Command::new("sysctl")
        .args(["-n", name])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}
