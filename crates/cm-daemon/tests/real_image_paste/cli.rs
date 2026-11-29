use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::Program;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

use super::support::{Config, Result, Stream, WAIT, save, sha};

const HOST: &str = include_str!("host_cli.py");
const GUEST: &str = include_str!("cli_guest.py");

pub(super) async fn with_vm() -> Result<()> {
    super::creator::run_with(Some(clipboard().await?)).await
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Clipboard {
    sha256: String,
    bytes: usize,
    width: u32,
    height: u32,
}

pub(super) async fn clipboard() -> Result<Clipboard> {
    let png = cm_platform::clipboard_image::capture_png()
        .await
        .map_err(|_| "native clipboard image capture failed")?
        .ok_or("the current clipboard must contain an image")?
        .into_png();
    if png.len() < 24 || &png[12..16] != b"IHDR" {
        return Err("native capture did not return a PNG".into());
    }
    Ok(Clipboard {
        sha256: sha(&png),
        bytes: png.len(),
        width: u32::from_be_bytes(png[16..20].try_into().map_err(|_| "PNG width missing")?),
        height: u32::from_be_bytes(png[20..24].try_into().map_err(|_| "PNG height missing")?),
    })
}

pub(super) fn check_program(path: &Path, expected: &str) -> Result<()> {
    let metadata = fs::symlink_metadata(path).map_err(|_| "host CLI is missing")?;
    if !path.is_absolute()
        || !metadata.is_file()
        || metadata.len() > 128 * 1024 * 1024
        || path
            .components()
            .any(|part| part.as_os_str().to_string_lossy().ends_with(".app"))
        || sha(&fs::read(path).map_err(|_| "host CLI cannot be read")?) != expected
    {
        return Err("host CLI must be the reviewed standalone executable".into());
    }
    Ok(())
}

struct Host {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Host {
    async fn start(config: &Config, path: &Path, expected: &str, args: &Value) -> Result<Self> {
        check_program(path, expected)?;
        let mut command = tokio::process::Command::new("/usr/bin/python3");
        command.args(["-I", "-u", "-c", HOST]);
        command.current_dir(&config.fixture_root);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cm_platform::spawn_child(&mut command)
            .map_err(|_| "could not start the owned host PTY controller")?;
        let input = child.stdin.take().ok_or("host controller stdin missing")?;
        let output = BufReader::new(
            child
                .stdout
                .take()
                .ok_or("host controller stdout missing")?,
        );
        let mut result = Self {
            child,
            input: Some(input),
            output,
        };
        let payload = json!({"program":path,"sha256":expected,"root":config.fixture_root,
            "cwd":config.project,"instance":config.instance,"args":args});
        // The child waits for this single bounded configuration before it can start cm.
        result.send(&payload).await?;
        Ok(result)
    }

    async fn send(&mut self, value: &Value) -> Result<()> {
        self.input
            .as_mut()
            .ok_or("host input closed")?
            .write_all(format!("{value}\n").as_bytes())
            .await
            .map_err(|_| "host controller input failed".into())
    }

    async fn next(&mut self, expected: &str) -> Result<Value> {
        let read = async {
            let mut bytes = Vec::new();
            loop {
                let byte = self
                    .output
                    .read_u8()
                    .await
                    .map_err(|_| "host controller ended early")?;
                if byte == b'\n' {
                    break;
                }
                if bytes.len() == 16 * 1024 {
                    return Err("host controller response too large".into());
                }
                bytes.push(byte);
            }
            let value: Value =
                serde_json::from_slice(&bytes).map_err(|_| "invalid host response")?;
            if value["stage"] != expected {
                return Err(format!("unexpected host stage: {}", value["stage"]));
            }
            Ok(value)
        };
        tokio::time::timeout(WAIT, read)
            .await
            .map_err(|_| "host controller timed out")?
    }

    async fn finish(&mut self) -> Result<Value> {
        let _ = self.send(&json!({"op":"finish"})).await;
        self.input.take();
        let value = self.next("host_finished").await?;
        let status = tokio::time::timeout(Duration::from_secs(12), self.child.wait())
            .await
            .map_err(|_| "host controller did not finish")?
            .map_err(|_| "host controller could not be reaped")?;
        if !status.success()
            || value["normalExit"] != true
            || value["eof"] != true
            || !value["failure"].is_null()
        {
            return Err("public cm CLI did not exit normally with complete EOF".into());
        }
        Ok(value)
    }
}

async fn inspect_upload(config: &Config) -> Result<Value> {
    let mut probe = Stream::open(
        config,
        Program::Shell {
            argv: Some(vec![
                "python3".into(),
                "-B".into(),
                "-c".into(),
                GUEST.into(),
            ]),
        },
        false,
    )
    .await?;
    probe.finish().await?;
    serde_json::from_slice(&probe.output).map_err(|_| "invalid upload metadata".into())
}

pub(super) async fn run(
    config: Config,
    program: &Path,
    program_sha: &str,
    expected: &Clipboard,
) -> Result<()> {
    let directory = config.fixture_root.join("cli-acceptance");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .map_err(|_| "CLI acceptance directory must be new")?;
    let mut report = json!({"passed":false,"expectedClipboard":expected,
        "hostCliSha256":program_sha,"physicalClipboardRead":true,"physicalClipboardWritten":false,
        "externalModel":false,"existingAccountsTouched":false,"enterSubmitted":false});
    report["preflight"] = super::preflight(&config).await?;
    if clipboard().await? != *expected {
        return Err("clipboard changed during VM preparation".into());
    }
    let mut guest = Stream::open(
        &config,
        Program::Shell {
            argv: Some(vec![
                "python3".into(),
                "-B".into(),
                "-c".into(),
                super::CONTROLLER.into(),
            ]),
        },
        false,
    )
    .await?;
    let mut host = None;
    let result: Result<()> = async {
        let request = json!({"nonce":config.nonce,"binary":config.cli_path,"sha256":config.cli_sha256,"cwd":config.project,
            "modules":{"image_api.py":STANDARD.encode(super::API),"image_png.py":STANDARD.encode(super::PNG),"image_probe.py":STANDARD.encode(super::PROBE)}});
        guest.input(format!("{request}\n").as_bytes()).await?;
        let boot = guest.json("ready").await?;
        if boot["cliSha256"] != config.cli_sha256 || boot["nonce"] != config.nonce || boot["guestMachine"] != "aarch64" {
            return Err("guest bootstrap differs from the reviewed fixture".into());
        }
        report["guest"] = json!({"bootId":boot["guestBootId"],"cliVersion":boot["cliVersion"],"cliSha256":boot["cliSha256"]});
        host = Some(Host::start(&config, program, program_sha, &boot["args"]).await?);
        let active = host.as_mut().ok_or("host controller missing")?;
        report["hostReady"] = active.next("host_ready").await?;
        active.send(&json!({"op":"paste"})).await?;
        report["chip"] = active.next("chip").await?;
        let uploaded = inspect_upload(&config).await?;
        let files = uploaded["files"].as_array().ok_or("upload files missing")?;
        if uploaded["roots"] != 1 || files.len() != 1 || files[0]["sha256"] != expected.sha256
            || files[0]["bytes"] != expected.bytes || files[0]["width"] != expected.width || files[0]["height"] != expected.height {
            return Err("guest image differs from the native clipboard capture".into());
        }
        report["guestImage"] = uploaded;
        let snapshot = guest.command("snapshot", "snapshot").await?;
        if snapshot["apiReceipts"] != json!([]) { return Err("image paste unexpectedly submitted a model request".into()); }
        report["modelRequests"] = 0.into();
        if clipboard().await? != *expected { return Err("clipboard changed before verification".into()); }
        report["clipboardUnchanged"] = true.into();
        Ok(())
    }.await;
    let host_ended = match host.as_mut() {
        Some(value) => value.finish().await,
        None => Err("host CLI was not started".into()),
    };
    if let Ok(value) = &host_ended {
        report["hostFinished"] = value.clone();
    }
    let no_model = if host_ended.is_ok() {
        guest
            .command("snapshot", "snapshot")
            .await
            .is_ok_and(|snapshot| snapshot["apiReceipts"] == json!([]))
    } else {
        false
    };
    report["noModelRequestAfterExit"] = no_model.into();
    let finish = guest.command("finish", "finished").await;
    let restored = finish
        .as_ref()
        .is_ok_and(|v| v["ownLauncherRestored"] == true);
    report["ownLauncherRestored"] = restored.into();
    let guest_ended = guest.finish().await;
    report["controllerNormalEof"] = guest_ended.is_ok().into();
    report["passed"] =
        (result.is_ok() && host_ended.is_ok() && restored && guest_ended.is_ok() && no_model)
            .into();
    if let Err(error) = &result {
        report["failure"] = error.clone().into();
    }
    if let Err(error) = &host_ended {
        report["hostCleanupFailure"] = error.clone().into();
    }
    save(&directory.join("receipt.json"), &report)?;
    result?;
    host_ended?;
    guest_ended?;
    if !no_model {
        return Err("unexpected model request or missing final snapshot".into());
    }
    if !restored {
        return Err("fixture launcher was not restored".into());
    }
    Ok(())
}
