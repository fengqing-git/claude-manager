use std::path::Path;
use std::time::Duration;

use cm_client::{Client, SessionEvent};
use cm_model::InstanceId;
use cm_proto::{AddFolder, AttachParams, ExitStatus, Program, method};
use serde_json::Value;

use super::super::{Result, VERIFY, api_code, failed};
use super::daemon::Running;

pub(super) async fn share(client: &Client, id: InstanceId, path: &Path) -> Result<()> {
    let listed = client
        .call::<method::FolderList>(())
        .await
        .map_err(api_code)?;
    if let Some(folder) = listed
        .iter()
        .find(|folder| folder.path == path.to_string_lossy())
    {
        return super::config::ensure(
            folder.instances == vec![id],
            "unexpected_existing_fixture_share",
        );
    }
    client
        .call::<method::FolderAdd>(AddFolder {
            path: path.to_string_lossy().into_owned(),
            instances: vec![id.to_string()],
            replace: false,
        })
        .await
        .map_err(api_code)?;
    Ok(())
}

pub(super) async fn linux(
    daemon: &Running,
    id: InstanceId,
    project: &Path,
    args: &[String],
) -> Result<Value> {
    shell_json(daemon, id, project, VERIFY, args).await
}

pub(super) async fn shell_json(
    daemon: &Running,
    id: InstanceId,
    project: &Path,
    script: &str,
    args: &[String],
) -> Result<Value> {
    let argv = vec![
        "/usr/bin/python3".into(),
        "-I".into(),
        "-c".into(),
        script.into(),
    ]
    .into_iter()
    .chain(args.iter().cloned())
    .collect();
    let mut session = cm_client::attach(
        &daemon.connection(),
        AttachParams {
            instance: id.to_string(),
            program: Program::Shell { argv: Some(argv) },
            cwd: project.to_string_lossy().into_owned(),
            tty: None,
            env: Default::default(),
            origin: "owned portable Linux verification".into(),
            clipboard: false,
            sub_session: false,
        },
    )
    .await
    .map_err(api_code)?;
    let mut output = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut exit = None;
    while let Some(event) = tokio::time::timeout_at(deadline, session.next_event())
        .await
        .map_err(|_| failed("linux_verify_timeout"))?
    {
        match event {
            SessionEvent::Stdout(bytes) => {
                output.extend_from_slice(&bytes);
                if output.len() > 65536 {
                    return Err(failed("linux_verify_output_limit"));
                }
            }
            SessionEvent::Exit(status) => exit = Some(status),
            SessionEvent::Failed(error) => return Err(api_code(error)),
            SessionEvent::Stderr(_) | SessionEvent::Clipboard(_) => {
                return Err(failed("linux_verify_unexpected_event"));
            }
            _ => {}
        }
    }
    if exit != Some(ExitStatus::Code(0)) {
        return Err(failed("linux_verify_failed_exit"));
    }
    serde_json::from_slice(&output).map_err(|_| failed("linux_verify_json"))
}
