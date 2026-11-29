use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use cm_client::{ConnectOptions, Session, SessionControl, SessionEvent};
use cm_model::Profile;
use cm_platform::Paths;
use cm_proto::{AttachParams, ClientKind, ExitStatus, Program, TerminalEnv, TtyRequest};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub type Result<T> = std::result::Result<T, String>;
pub const WAIT: Duration = Duration::from_secs(90);
pub const ARM_SHA: &str = "55cdb8e162d190432696ea54010e0fca2e18d06fa7a7127fd563b9ffd4f22624";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub fixture_root: PathBuf,
    pub nonce: String,
    pub daemon_data_dir: PathBuf,
    pub instance: cm_model::InstanceId,
    pub project: PathBuf,
    pub cli_path: String,
    pub cli_sha256: String,
    pub runtime_platform: String,
}

pub fn read_config() -> Result<Config> {
    let file = std::env::var_os("CM_IMAGE_PASTE_ACCEPTANCE_CONFIG")
        .ok_or("explicit fixture config is required")?;
    let metadata = fs::symlink_metadata(&file).map_err(|_| "fixture config is missing")?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 {
        return Err("invalid fixture config".into());
    }
    let config: Config = serde_json::from_slice(&fs::read(file).map_err(|_| "config read failed")?)
        .map_err(|_| "invalid fixture config")?;
    if config.nonce.len() != 32
        || !config
            .nonce
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || config.runtime_platform != "macos-vz-linux-arm64"
        || config.cli_sha256 != ARM_SHA
    {
        return Err("config must name the pinned isolated Mac fixture".into());
    }
    let expected = format!("cm-real-image-{}.noindex", config.nonce);
    if config
        .fixture_root
        .file_name()
        .and_then(|name| name.to_str())
        != Some(&expected)
    {
        return Err("fixture root must contain its unique nonce".into());
    }
    let root = canonical(&config.fixture_root)?;
    let metadata = fs::symlink_metadata(&root).map_err(|_| "private root is missing")?;
    if metadata.mode() & 0o777 != 0o700 || metadata.uid() != nix::unistd::Uid::current().as_raw() {
        return Err("fixture root must be private and owned".into());
    }
    if !canonical(&config.daemon_data_dir)?.starts_with(&root)
        || !canonical(&config.project)?.starts_with(&root)
        || config.daemon_data_dir == config.project
    {
        return Err("daemon data and project must belong to the isolated fixture".into());
    }
    let marker: Value = serde_json::from_slice(
        &fs::read(root.join("fixture.json")).map_err(|_| "fixture marker is required")?,
    )
    .map_err(|_| "invalid fixture marker")?;
    if marker["nonce"] != config.nonce || marker["scope"] != "isolated-cm-image-real-vm" {
        return Err("fixture marker does not match this run".into());
    }
    Ok(config)
}

pub fn canonical(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).map_err(|_| "a required fixture path is missing".into())
}

pub fn options(config: &Config) -> ConnectOptions {
    let paths = Paths::with_root(Profile::Dev, config.daemon_data_dir.clone());
    ConnectOptions::existing(ClientKind::Cli, paths.socket())
}

pub fn artifacts(config: &Config) -> Result<PathBuf> {
    let path = config.fixture_root.join("acceptance");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .map_err(|_| "acceptance artifacts must be a new directory")?;
    Ok(path)
}

pub fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn save(path: &Path, value: &Value) -> Result<()> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|_| "receipt serialization failed")?,
    )
    .map_err(|_| "receipt write failed")?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| "receipt permissions failed".into())
}

pub struct Stream {
    pub session: Session,
    pub control: SessionControl,
    pub output: Vec<u8>,
    pub ready: bool,
    pub exited: Option<ExitStatus>,
    pub eof: bool,
    json_cursor: usize,
    tty: bool,
}

impl Stream {
    pub async fn open(config: &Config, program: Program, tty: bool) -> Result<Self> {
        let session = cm_client::attach(
            &options(config),
            AttachParams {
                instance: config.instance.to_string(),
                program,
                cwd: config.project.to_string_lossy().into_owned(),
                tty: tty.then(|| TtyRequest {
                    cols: 120,
                    rows: 40,
                    term: "xterm-256color".into(),
                }),
                env: TerminalEnv::default(),
                origin: "isolated synthetic image acceptance".into(),
                clipboard: false,
                sub_session: false,
            },
        )
        .await
        .map_err(|error| error.code.to_string())?;
        let control = session.control();
        Ok(Self {
            session,
            control,
            output: Vec::new(),
            ready: false,
            exited: None,
            eof: false,
            json_cursor: 0,
            tty,
        })
    }

    pub async fn next(&mut self, deadline: tokio::time::Instant) -> Result<Option<SessionEvent>> {
        let event = tokio::time::timeout_at(deadline, self.session.next_event())
            .await
            .map_err(|_| "fixture stream timed out")?;
        match &event {
            Some(SessionEvent::Stdout(data)) => {
                let mut query = self.output[self.output.len().saturating_sub(3)..].to_vec();
                query.extend_from_slice(data);
                if self.tty && query.windows(4).any(|bytes| bytes == b"\x1b[6n") {
                    self.input(b"\x1b[1;1R").await?;
                }
                if self.output.len().saturating_add(data.len()) > 8 * 1024 * 1024 {
                    return Err("fixture terminal output exceeded its limit".into());
                }
                self.output.extend_from_slice(data);
            }
            Some(SessionEvent::Stderr(_)) => return Err("unexpected fixture stderr".into()),
            Some(SessionEvent::Ready) => self.ready = true,
            Some(SessionEvent::Exit(status)) => self.exited = Some(*status),
            Some(SessionEvent::Failed(error)) => return Err(error.code.to_string()),
            Some(SessionEvent::Clipboard(_)) => return Err("unexpected clipboard event".into()),
            None => self.eof = true,
            _ => {}
        }
        Ok(event)
    }

    pub async fn input(&self, data: &[u8]) -> Result<()> {
        self.control
            .send_input(Bytes::copy_from_slice(data))
            .await
            .map_err(|error| error.code.to_string())
    }

    pub async fn command(&mut self, operation: &str, stage: &str) -> Result<Value> {
        self.input(format!("{{\"op\":\"{operation}\"}}\n").as_bytes())
            .await?;
        self.json(stage).await
    }

    pub async fn json(&mut self, stage: &str) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            if let Some(length) = self.output[self.json_cursor..]
                .iter()
                .position(|byte| *byte == b'\n')
            {
                let end = self.json_cursor + length;
                let value: Value = serde_json::from_slice(&self.output[self.json_cursor..end])
                    .map_err(|_| "invalid fixture controller line")?;
                self.json_cursor = end + 1;
                if value["stage"] != stage {
                    return Err("unexpected fixture controller stage".into());
                }
                return Ok(value);
            }
            if self.next(deadline).await?.is_none() {
                return Err("fixture controller ended early".into());
            }
        }
    }

    pub async fn finish(&mut self) -> Result<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while self.next(deadline).await?.is_some() {}
        if self.exited != Some(ExitStatus::Code(0)) || !self.eof {
            return Err("fixture session did not exit normally with EOF".into());
        }
        Ok(())
    }
}

pub fn plain(bytes: &[u8]) -> String {
    let (mut result, mut index) = (Vec::new(), 0);
    while index < bytes.len() {
        if bytes[index] == 0x1b && bytes.get(index + 1) == Some(&b'[') {
            index += 2;
            while index < bytes.len() && !(0x40..=0x7e).contains(&bytes[index]) {
                index += 1;
            }
        } else if bytes[index] == 0x1b && bytes.get(index + 1) == Some(&b']') {
            index += 2;
            while index < bytes.len() && bytes[index] != 7 {
                if bytes[index] == 0x1b && bytes.get(index + 1) == Some(&b'\\') {
                    index += 1;
                    break;
                }
                index += 1;
            }
        } else {
            result.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

pub fn has_chip(bytes: &[u8], number: u32) -> bool {
    let text: String = plain(bytes)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    text.contains(&format!("[Image#{number}]")) || text.contains(&format!("[Image{number}]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_labels_survive_ansi_but_hidden_paths_do_not_count() {
        assert!(has_chip(b"\x1b[32m[Image #2]\x1b[0m", 2));
        assert!(!has_chip(b"/tmp/synthetic-owned.png", 1));
        assert!(!has_chip(
            b"\x1b]8;;file:///tmp/[Image#1]\x1b\\path\x1b]8;;\x1b\\",
            1
        ));
        assert!(!has_chip(b"[Image #1]", 2));
    }
}
