//! Explicit real-VM acceptance. See cm-instance/tests/fixtures/IMAGE-TRANSPORT.md.
//! The `fake` feature only bypasses membership; this runner refuses RuntimeKind::Fake.
#![cfg(all(target_os = "macos", feature = "fake"))]

#[path = "real_image_paste/cli.rs"]
mod cli;
#[path = "real_image_paste/creator.rs"]
mod creator;
#[path = "real_image_paste/support.rs"]
mod support;
use support::{
    Config, Result, Stream, WAIT, artifacts, canonical, has_chip, options, plain, read_config,
    save, sha,
};

use std::fs;
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use cm_client::{Client, SessionEvent};
use cm_model::Profile;
use cm_proto::{InstanceState, Program, RuntimeKind, method};
use serde_json::{Value, json};

const CONTROLLER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cm-instance/tests/fixtures/image_transport_guest.py"
));
const API: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cm-instance/tests/fixtures/image_api.py"
));
const PNG: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cm-instance/tests/fixtures/image_png.py"
));
const PROBE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cm-instance/tests/fixtures/image_probe.py"
));

async fn preflight(config: &Config) -> Result<Value> {
    let client = Client::connect(&options(config))
        .await
        .map_err(|error| error.code.to_string())?;
    let snapshot = client
        .call::<method::SystemSnapshot>(())
        .await
        .map_err(|error| error.code.to_string())?;
    if snapshot.system.runtime != RuntimeKind::Real
        || snapshot.system.profile != Profile::Dev
        || canonical(Path::new(&snapshot.system.data_dir))? != canonical(&config.daemon_data_dir)?
        || snapshot.instances.len() != 1
        || snapshot.system.sessions != 0
    {
        return Err("daemon is not the empty isolated real-runtime fixture".into());
    }
    let account = &snapshot.instances[0];
    if account.instance.id != config.instance
        || !account
            .instance
            .name
            .as_str()
            .starts_with("Owned image fixture")
        || account.instance.share_sessions
        || account.instance.sync_host_sessions
        || account.status.state != InstanceState::Running
    {
        return Err("the sole fixture account must already run with sharing disabled".into());
    }
    if snapshot.folders.len() != 1
        || canonical(Path::new(&snapshot.folders[0].path))? != canonical(&config.project)?
        || snapshot.folders[0].instances != [config.instance]
        || fs::read_dir(&config.project)
            .map_err(|_| "fixture project is unreadable")?
            .next()
            .is_some()
    {
        return Err("the sole shared project must be the new empty fixture directory".into());
    }
    Ok(
        json!({"runtime": "real", "runtimePlatform": config.runtime_platform,
        "daemonPid": snapshot.system.pid, "instance": config.instance,
        "privateDaemonDataVerified": true, "hostSessionSharing": false}),
    )
}

async fn run_cli(
    config: &Config,
    guest: &mut Stream,
    bootstrap: &Value,
    directory: &Path,
    report: &mut Value,
) -> Result<()> {
    let args: Vec<String> = serde_json::from_value(bootstrap["args"].clone())
        .map_err(|_| "invalid fixture CLI arguments")?;
    if bootstrap["nonce"] != config.nonce
        || bootstrap["cwd"] != config.project.to_string_lossy().as_ref()
        || bootstrap["cliSha256"] != config.cli_sha256
        || bootstrap["guestPlatform"] != "linux"
        || bootstrap["guestMachine"] != "aarch64"
    {
        return Err("guest bootstrap does not match the isolated ARM fixture".into());
    }
    report["guest"] = json!({"platform": bootstrap["guestPlatform"], "machine": bootstrap["guestMachine"],
        "bootId": bootstrap["guestBootId"], "cliVersion": bootstrap["cliVersion"],
        "cliSha256": bootstrap["cliSha256"], "session": bootstrap["session"]});
    let encoded = bootstrap["images"]
        .as_array()
        .filter(|images| images.len() == 2)
        .ok_or("fixture requires two synthetic images")?;
    let mut images = Vec::new();
    for (index, encoded) in encoded.iter().enumerate() {
        let png = STANDARD
            .decode(encoded.as_str().ok_or("invalid synthetic image")?)
            .map_err(|_| "invalid synthetic image encoding")?;
        if png.len() > 8 * 1024 * 1024 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("invalid bounded fixture image".into());
        }
        fs::write(directory.join(format!("source-{}.png", index + 1)), &png)
            .map_err(|_| "synthetic artifact write failed")?;
        images.push(Bytes::from(png));
    }
    let mut terminal = Stream::open(config, Program::Claude { args }, true).await?;
    let result = async {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let text = plain(&terminal.output);
            if terminal.ready && text.contains('❯') {
                break;
            }
            if terminal.next(deadline).await?.is_none() || terminal.exited.is_some() {
                return Err("isolated Claude did not reach its prompt".into());
            }
        }
        terminal
            .control
            .paste_image(11, images[0].clone())
            .await
            .map_err(|error| error.code.to_string())?;
        let deadline = tokio::time::Instant::now() + WAIT;
        let mut acknowledged = false;
        while !acknowledged || !has_chip(&terminal.output, 1) {
            match terminal.next(deadline).await? {
                Some(SessionEvent::ImagePasted {
                    id: 11,
                    error: None,
                }) => acknowledged = true,
                Some(SessionEvent::ImagePasted { .. }) => {
                    return Err("first image was rejected or misrouted".into());
                }
                None => return Err("Claude ended before its image chip".into()),
                _ => {}
            }
        }
        report["firstImageAckAndChipBeforeEnter"] = true.into();
        let before_submit = guest.command("snapshot", "snapshot").await?;
        if before_submit["apiReceipts"] != json!([]) {
            return Err("an image paste submitted the prompt without Enter".into());
        }
        report["beforeSubmit"] = before_submit;
        terminal.input(b" CM_TRANSPORT_SYNTHETIC_ONLY").await?;
        let deadline = tokio::time::Instant::now() + WAIT;
        while !plain(&terminal.output).contains("CM_TRANSPORT_SYNTHETIC_ONLY") {
            if terminal.next(deadline).await?.is_none() {
                return Err("draft text did not reach the terminal".into());
            }
        }
        terminal
            .control
            .paste_image(12, images[1].clone())
            .await
            .map_err(|error| error.code.to_string())?;
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            match terminal.next(deadline).await? {
                Some(SessionEvent::ImagePasted {
                    id: 12,
                    error: None,
                }) => break,
                Some(SessionEvent::ImagePasted { .. }) => {
                    return Err("second image was rejected or misrouted".into());
                }
                None => return Err("Claude ended before its second image acknowledgment".into()),
                _ => {}
            }
        }
        report["secondChipBeforeImmediateEnter"] = has_chip(&terminal.output, 2).into();
        report["diagnosticDelimiterBeforeEnter"] = false.into();
        terminal.input(b"\r").await?;
        let deadline = tokio::time::Instant::now() + WAIT;
        while !plain(&terminal.output).contains("CM_IMAGE_FIXTURE_OK")
            || !has_chip(&terminal.output, 2)
        {
            if terminal.next(deadline).await?.is_none() {
                return Err("synthetic image reply did not arrive".into());
            }
        }
        terminal.input(b"\x03/exit\r").await?;
        terminal.finish().await?;
        report["cliNormalExitAndEof"] = true.into();
        let verified = guest.command("verify", "verified").await?;
        if verified["historyEmbedded"] != true
            || verified["ownUploadRootsRemoved"] != true
            || verified["resumePixelsMatch"] != true
            || verified["cliStillSame"] != true
        {
            return Err("real transport, cleanup, history or resume verification failed".into());
        }
        report["verified"] = verified;
        Ok(())
    }
    .await;
    if result.is_err()
        && let Ok(snapshot) = guest.command("snapshot", "snapshot").await
    {
        report["failedSnapshot"] = snapshot;
    }
    if !terminal.eof {
        let _ = tokio::time::timeout(Duration::from_secs(3), terminal.control.close()).await;
    }
    fs::write(directory.join("claude.pty"), &terminal.output)
        .map_err(|_| "terminal artifact write failed")?;
    result
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the explicitly prepared fresh private Mac fixture; see IMAGE-TRANSPORT.md"]
async fn real_cm_image_paste_keeps_two_images_and_resume_after_cleanup() -> Result<()> {
    acceptance(read_config()?).await
}

async fn acceptance(config: Config) -> Result<()> {
    let directory = artifacts(&config)?;
    let mut report = json!({"passed": false, "scope": {"cmImageTransport": true,
        "freshPrivateVmOnly": true, "physicalClipboard": false, "externalModel": false},
        "sourceSha256": {"controller": sha(CONTROLLER.as_bytes()), "api": sha(API.as_bytes()),
            "png": sha(PNG.as_bytes()), "semantics": sha(PROBE.as_bytes())}});
    let executable = std::env::current_exe().map_err(|_| "test executable path is unavailable")?;
    let executable_sha =
        sha(&fs::read(&executable).map_err(|_| "test executable cannot be hashed")?);
    report["testExecutableSha256"] = executable_sha.clone().into();
    match preflight(&config).await {
        Ok(value) => report["preflight"] = value,
        Err(error) => {
            report["failure"] = error.clone().into();
            save(&directory.join("receipt.json"), &report)?;
            return Err(error);
        }
    }
    let mut guest = match Stream::open(
        &config,
        Program::Shell {
            argv: Some(vec![
                "python3".into(),
                "-B".into(),
                "-c".into(),
                CONTROLLER.into(),
            ]),
        },
        false,
    )
    .await
    {
        Ok(value) => value,
        Err(error) => {
            report["failure"] = error.clone().into();
            save(&directory.join("receipt.json"), &report)?;
            return Err(error);
        }
    };
    let result = async {
        let request = json!({"nonce": config.nonce, "binary": config.cli_path,
            "sha256": config.cli_sha256, "cwd": config.project,
            "modules": {"image_api.py": STANDARD.encode(API), "image_png.py": STANDARD.encode(PNG),
                "image_probe.py": STANDARD.encode(PROBE)}});
        guest.input(format!("{request}\n").as_bytes()).await?;
        let bootstrap = guest.json("ready").await?;
        run_cli(&config, &mut guest, &bootstrap, &directory, &mut report).await
    }
    .await;
    let finish = guest.command("finish", "finished").await;
    let restored = finish
        .as_ref()
        .is_ok_and(|value| value["ownLauncherRestored"] == true);
    report["ownLauncherRestored"] = restored.into();
    let ended = if restored {
        guest.finish().await
    } else {
        Err("fixture launcher restoration failed".into())
    };
    if !guest.eof {
        let _ = tokio::time::timeout(Duration::from_secs(3), guest.control.close()).await;
    }
    fs::write(directory.join("controller.stdout"), &guest.output)
        .map_err(|_| "controller artifact write failed")?;
    let executable_same =
        sha(&fs::read(executable).map_err(|_| "test executable cannot be rehashed")?)
            == executable_sha;
    report["testExecutableStillSame"] = executable_same.into();
    report["passed"] = (result.is_ok() && ended.is_ok() && executable_same).into();
    if let Err(error) = &result {
        report["failure"] = error.clone().into();
    }
    save(&directory.join("receipt.json"), &report)?;
    result?;
    if !executable_same {
        return Err("test executable changed during acceptance".into());
    }
    ended
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "creates one fresh private 2 GiB VM and shuts it down; requires reviewed creator config"]
async fn fresh_vz_fixture_runs_real_image_transport_and_shuts_down() -> Result<()> {
    creator::run().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "reads the current macOS image clipboard and opens one new private fixture; requires reviewed CLI seed"]
async fn fresh_vz_fixture_runs_host_cli_control_v_and_shuts_down() -> Result<()> {
    cli::with_vm().await
}
