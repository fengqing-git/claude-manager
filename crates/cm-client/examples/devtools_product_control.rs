//! Local acceptance control only. This program never starts a daemon or runs Claude.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_model::{FolderId, InstanceId, Profile};
use cm_proto::method::{self, Unary};
use cm_proto::{
    AddFolder, ClientKind, FolderTarget, InstanceState, InstanceTarget, McpRoute, McpSource,
    SetMcpEnabled,
};
use serde_json::{Value, json};

const ACCOUNT: &str = "01a163b2-a439-7527-8bc6-60e8e2e9b68f";
const SERVER: &str = "builtin:chrome-devtools";

struct Arguments {
    action: String,
    socket: PathBuf,
    expected_pid: u32,
    expected_start_us: u64,
    expected_folder_identity: Option<cm_model::FolderIdentity>,
    active_shell: Option<(u32, u64)>,
    project: PathBuf,
    share_id: Option<FolderId>,
    execute: bool,
}

fn arguments() -> Result<Arguments, &'static str> {
    let mut values = std::env::args().skip(1);
    let action = values.next().ok_or("action_required")?;
    if !matches!(
        action.as_str(),
        "inspect" | "share" | "unshare" | "enable" | "disable"
    ) {
        return Err("action_not_allowed");
    }
    let (mut instance, mut install_root, mut expected_start_us, mut file_id, mut birth_ns) =
        (None, None, None, None, None);
    let (mut socket, mut expected_pid, mut project, mut share_id, mut execute) =
        (None, None, None, None, false);
    let (mut active_shell_pid, mut active_shell_start_us) = (None, None);
    while let Some(key) = values.next() {
        match key.as_str() {
            "--active-shell-pid" if active_shell_pid.is_none() => {
                active_shell_pid = Some(
                    values
                        .next()
                        .and_then(|value| value.parse::<u32>().ok())
                        .filter(|value| *value > 0)
                        .ok_or("active_shell_pid_required")?,
                );
            }
            "--active-shell-start-us" if active_shell_start_us.is_none() => {
                active_shell_start_us = Some(
                    values
                        .next()
                        .and_then(|value| value.parse::<u64>().ok())
                        .filter(|value| *value > 0)
                        .ok_or("active_shell_start_time_required")?,
                );
            }
            "--instance" if instance.is_none() => instance = values.next(),
            "--install-root" if install_root.is_none() => install_root = values.next(),
            "--expect-start-us" if expected_start_us.is_none() => {
                expected_start_us = Some(
                    values
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                        .filter(|v| *v > 0)
                        .ok_or("valid_start_time_required")?,
                );
            }
            "--expect-file-id" if file_id.is_none() => {
                file_id = Some(
                    values
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                        .ok_or("valid_file_id_required")?,
                );
            }
            "--expect-birth-ns" if birth_ns.is_none() => {
                birth_ns = Some(
                    values
                        .next()
                        .and_then(|v| v.parse::<i64>().ok())
                        .ok_or("valid_birth_ns_required")?,
                );
            }
            "--socket" if socket.is_none() => {
                socket = Some(PathBuf::from(values.next().ok_or("socket_required")?));
            }
            "--expect-pid" if expected_pid.is_none() => {
                expected_pid = Some(
                    values
                        .next()
                        .and_then(|value| value.parse::<u32>().ok())
                        .filter(|value| *value != 0)
                        .ok_or("valid_pid_required")?,
                );
            }
            "--project" if project.is_none() => {
                project = Some(PathBuf::from(values.next().ok_or("project_required")?));
            }
            "--share-id" if share_id.is_none() => {
                share_id = Some(
                    values
                        .next()
                        .and_then(|value| value.parse().ok())
                        .ok_or("valid_share_id_required")?,
                );
            }
            "--execute" if !execute => execute = true,
            _ => return Err("unknown_or_duplicate_argument"),
        }
    }
    if action != "inspect" && !execute {
        return Err("mutation_requires_execute_and_outer_user_approval_guard");
    }
    let active_shell = match (active_shell_pid, active_shell_start_us) {
        (Some(pid), Some(start_us)) if action == "disable" => Some((pid, start_us)),
        (None, None) => None,
        _ => return Err("active_shell_binding_is_only_valid_for_demo_disable"),
    };
    let socket = socket.ok_or("socket_required")?;
    let project = project.ok_or("project_required")?;
    if instance.as_deref() != Some(ACCOUNT)
        || install_root.as_deref() != Some(r"D:\Claude Manager")
        || socket != Path::new(r"C:\Users\user1\AppData\Local\dev.zoe.claude-manager\run\cm.sock")
    {
        return Err("exact_approved_installation_and_account_required");
    }
    if !socket.is_absolute() || !project.is_absolute() {
        return Err("absolute_local_paths_required");
    }
    let home = cm_client::user_home_dir().map_err(|_| "home_unavailable")?;
    let expected_name = "cm-devtools-product-53ccb17fa48c496f8ae5a9a539066b65";
    if project.parent() != Some(home.as_path())
        || project.file_name().and_then(|name| name.to_str()) != Some(expected_name)
    {
        return Err("exact_own_project_required");
    }
    Ok(Arguments {
        action,
        socket,
        expected_pid: expected_pid.ok_or("pid_required")?,
        active_shell,
        expected_start_us: expected_start_us.ok_or("start_time_required")?,
        expected_folder_identity: match (file_id, birth_ns) {
            (Some(file_id), Some(birth_ns)) => Some(cm_model::FolderIdentity { file_id, birth_ns }),
            (None, None) => None,
            _ => return Err("both_folder_identity_fields_required"),
        },
        project,
        share_id,
        execute,
    })
}

async fn call<M: Unary>(client: &Client, params: M::Params) -> Result<M::Output, &'static str> {
    tokio::time::timeout(Duration::from_secs(60), client.call::<M>(params))
        .await
        .map_err(|_| "rpc_timeout")?
        .map_err(|_| "rpc_refused")
}

fn folded(path: &str) -> String {
    let rendered = path.replace('/', "\\");
    let local = rendered
        .strip_prefix(r"\\?\")
        .filter(|tail| {
            let bytes = tail.as_bytes();
            bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes[2] == b'\\'
        })
        .unwrap_or(&rendered);
    local.trim_end_matches('\\').to_ascii_lowercase()
}

fn overlaps(left: &str, right: &str) -> bool {
    let (left, right) = (folded(left), folded(right));
    left == right || left.starts_with(&(right.clone() + "\\")) || right.starts_with(&(left + "\\"))
}

fn own_folder(folder: &cm_proto::FolderView, path: &str, account: InstanceId) -> bool {
    folder.path == path && folder.instances == [account] && folder.read_only.is_empty()
}

async fn run(args: Arguments) -> Result<Value, &'static str> {
    let account: InstanceId = ACCOUNT.parse().map_err(|_| "account_constant_invalid")?;
    let daemon = cm_platform::ProcessIdentity::of(args.expected_pid)
        .map_err(|_| "daemon_identity_query_failed")?
        .ok_or("expected_daemon_not_running")?;
    if daemon.start_time_us != args.expected_start_us
        || daemon.executable != Path::new(r"D:\Claude Manager\cm-daemon.exe")
    {
        return Err("expected_installed_daemon_process_identity_differs");
    }
    let options = ConnectOptions::existing(ClientKind::Cli, args.socket);
    let client = tokio::time::timeout(Duration::from_secs(10), Client::connect(&options))
        .await
        .map_err(|_| "connect_timeout")?
        .map_err(|_| "existing_daemon_unavailable")?;
    let welcome = client.welcome();
    if welcome.pid != args.expected_pid || welcome.profile != Profile::Prod || welcome.outdated {
        return Err("fresh_production_daemon_identity_required");
    }
    let system = call::<method::SystemStatus>(&client, ()).await?;
    if system.pid != args.expected_pid || system.profile != Profile::Prod {
        return Err("daemon_identity_changed");
    }
    let instances = call::<method::InstanceList>(&client, ()).await?;
    if instances.len() != 1 || instances[0].instance.id != account {
        return Err("only_the_approved_demo_account_is_expected");
    }
    let selected = &instances[0];
    let browser = call::<method::BrowserStatusGet>(
        &client,
        InstanceTarget {
            instance: ACCOUNT.to_owned(),
        },
    )
    .await?;
    if args.action == "inspect" {
        let servers = call::<method::McpList>(&client, ()).await?;
        let entries: Vec<_> = servers
            .servers
            .iter()
            .filter(|entry| entry.id == SERVER)
            .collect();
        let builtin = match entries.as_slice() {
            [entry]
                if entry.source == McpSource::BuiltIn
                    && entry.route == McpRoute::ThisComputer
                    && entry.name == "cm-chrome-devtools" =>
            {
                json!({"visible":true,"id":entry.id,"name":entry.name,
                    "enabled":!entry.disabled_for.contains(&account),"problem":entry.problem})
            }
            [] => json!({"visible":false}),
            _ => return Err("builtin_catalog_contract_differs"),
        };
        let folders = call::<method::FolderList>(&client, ()).await?;
        let wanted = args.project.to_str().ok_or("project_encoding_invalid")?;
        let conflicts: Vec<_> = folders
            .iter()
            .filter(|folder| overlaps(&folder.path, wanted))
            .map(|folder| json!({"id":folder.id,"path":folder.path}))
            .collect();
        let vm_state = match selected.status.state {
            InstanceState::Stopped => "stopped",
            InstanceState::Starting { .. } => "starting",
            InstanceState::Running => "running",
            InstanceState::Stopping => "stopping",
            InstanceState::Failed { .. } => "failed",
            InstanceState::Deleting => "deleting",
        };
        return Ok(
            json!({"passed":true,"daemon_pid":system.pid,"profile":"prod",
            "running_vms":system.running,"sessions":system.sessions,
            "account_id":account,"account_command":selected.instance.slot.command(),
            "vm_state":vm_state,"account_sessions":selected.status.sessions,
            "has_proxy":selected.instance.proxy_id.is_some(),
            "browser":{"state":browser.state,"unavailable":browser.unavailable,
                "has_error":browser.error.is_some()},
            "builtin":builtin,"project_conflicts":conflicts,"mutation_requested":false}),
        );
    }
    if !args.execute {
        return Err("exclusive_idle_demo_session_required");
    }
    let mut revoked_session = None;
    if let Some((pid, start_us)) = args.active_shell {
        if args.action != "disable" || selected.status.sessions != 1 {
            return Err("exactly_one_owned_shell_required_for_active_disable");
        }
        let process = cm_platform::ProcessIdentity::of(pid)
            .map_err(|_| "active_shell_identity_query_failed")?
            .ok_or("active_shell_no_longer_running")?;
        if process.executable != Path::new(r"D:\Claude Manager\cm.exe")
            || process.start_time_us != start_us
        {
            return Err("active_shell_process_identity_differs");
        }
        let sessions = call::<method::InstanceSessions>(
            &client,
            InstanceTarget {
                instance: ACCOUNT.to_owned(),
            },
        )
        .await?;
        let [session] = sessions.as_slice() else {
            return Err("exactly_one_owned_api_session_required");
        };
        if session.instance != account
            || session.kind != cm_proto::SessionKind::Shell
            || session.client != ClientKind::Cli
            || session.origin != "pipe"
            || folded(&session.cwd)
                != folded(args.project.to_str().ok_or("project_encoding_invalid")?)
        {
            return Err("active_api_session_is_not_the_owned_project_shell");
        }
        revoked_session = Some(session.id);
    } else if selected.status.sessions != 0 {
        return Err("exclusive_idle_demo_session_required");
    }
    if args.action == "enable" || args.action == "disable" {
        let enabled = args.action == "enable";
        let server = call::<method::McpSetEnabled>(
            &client,
            SetMcpEnabled {
                server: SERVER.to_owned(),
                instance: ACCOUNT.to_owned(),
                enabled,
            },
        )
        .await?;
        if server.id != SERVER || server.disabled_for.contains(&account) == enabled {
            return Err("mcp_opt_in_did_not_match_request");
        }
        return Ok(
            json!({"passed":true,"server":SERVER,"account_id":account,"enabled":enabled,
            "revoked_owned_session":revoked_session,"active_shell_binding":args.active_shell}),
        );
    }
    let info = cm_platform::inspect_folder(Path::new(&args.project))
        .map_err(|_| "own_project_inspection_failed")?;
    if folded(&info.path) != folded(args.project.to_str().ok_or("project_encoding_invalid")?) {
        return Err("own_project_canonical_path_differs");
    }
    let before = call::<method::FolderList>(&client, ()).await?;
    if args.action == "share" {
        if std::fs::read_dir(&args.project)
            .map_err(|_| "own_project_unreadable")?
            .next()
            .is_some()
        {
            return Err("own_project_must_be_empty");
        }
        if before
            .iter()
            .any(|folder| overlaps(&folder.path, &info.path))
        {
            return Err("existing_share_overlaps_own_project");
        }
        let added = call::<method::FolderAdd>(
            &client,
            AddFolder {
                path: info.path.clone(),
                instances: vec![ACCOUNT.to_owned()],
                replace: false,
            },
        )
        .await?;
        if !own_folder(&added, &info.path, account)
            || before.iter().any(|folder| folder.id == added.id)
        {
            return Err("added_share_does_not_identify_a_new_demo_only_folder");
        }
        Ok(json!({"passed":true,"share_id":added.id,"path":added.path,
            "account_id":account,"writer":account,"source_was_empty":true,
            "file_id":info.identity.file_id.to_string(),"birth_ns":info.identity.birth_ns.to_string()}))
    } else {
        if args.expected_folder_identity != Some(info.identity) {
            return Err("owned_project_filesystem_identity_changed_do_not_remove");
        }
        let id = args.share_id.ok_or("owned_share_id_required")?;
        let current = before
            .iter()
            .find(|folder| folder.id == id)
            .ok_or("owned_share_id_no_longer_exists")?;
        if !own_folder(current, &info.path, account) {
            return Err("owned_share_metadata_changed_do_not_remove");
        }
        call::<method::FolderRemove>(&client, FolderTarget { id }).await?;
        let after = call::<method::FolderList>(&client, ()).await?;
        if after
            .iter()
            .any(|folder| folder.id == id || overlaps(&folder.path, &info.path))
        {
            return Err("owned_share_removal_not_confirmed");
        }
        Ok(json!({"passed":true,"removed_share_id":id,"path":info.path,
            "host_directory_deleted":false}))
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let result = match arguments() {
        Ok(args) => run(args).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => {
            println!("{value}");
            std::process::ExitCode::SUCCESS
        }
        Err(code) => {
            println!("{}", json!({"passed":false,"error_code":code}));
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::folded;

    #[test]
    fn canonical_local_disk_and_regular_disk_paths_compare_equally() {
        assert_eq!(
            folded(r"\\?\C:\Users\user1\cm-devtools-product-a"),
            folded(r"c:\users\user1\cm-devtools-product-a")
        );
    }

    #[test]
    fn non_disk_namespaces_do_not_become_local_drive_paths() {
        let local = folded(r"C:\Users\user1\cm-devtools-product-a");
        for other in [
            r"\\?\UNC\server\share\Users\user1\cm-devtools-product-a",
            r"\\?\GLOBALROOT\Device\C:\Users\user1\cm-devtools-product-a",
            r"\\.\C:\Users\user1\cm-devtools-product-a",
        ] {
            assert_ne!(folded(other), local);
        }
    }
}
