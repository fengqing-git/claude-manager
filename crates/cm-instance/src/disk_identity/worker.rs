use std::time::Duration;

use cm_guest::mounts::{DesiredMounts, MountOwner, ShareRoot};
use cm_guest::{GuestClient, RunOpts};
use cm_vm::Hypervisor;

use super::files::Plan;
use crate::error::{InstanceError, Result};

const START_LIMIT: Duration = Duration::from_secs(180);
const INITIALIZE_LIMIT: Duration = Duration::from_secs(300);

pub(super) async fn initialize(hypervisor: &dyn Hypervisor, plan: &Plan) -> Result<Vec<u8>> {
    hypervisor.prepare(&plan.spec).await?;
    let vm = hypervisor.launch(plan.spec.clone()).await?;
    // No NIC is connected to a gateway, so even the worker's boot has no network egress.
    let result = async {
        vm.control.start().await?;
        let client = tokio::time::timeout(START_LIMIT, async {
            loop {
                if let Ok(stream) = vm.guest.connect(22).await
                    && let Ok(client) = GuestClient::connect(stream, &plan.auth).await
                {
                    break client;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .map_err(|_| InstanceError::Timeout {
            operation: "starting the private disk initializer",
            timeout: START_LIMIT,
        })?;
        vm.shares.admit_guest();
        let layout = vm.shares.guest_mounts();
        let root = layout.root.clone();
        cm_guest::mounts::apply(
            &client,
            &DesiredMounts {
                root: ShareRoot {
                    fs_type: layout.fs_type,
                    source: layout.source,
                    path: layout.root,
                },
                owner: MountOwner {
                    user: plan.user.name.clone(),
                    uid: plan.user.uid,
                    home: plan.user.home.clone(),
                },
                binds: Vec::new(),
                sessions_key: None,
                session_files: Vec::new(),
            },
        )
        .await?;
        let disk = format!("{}/disk-identity/disk.img", root.trim_end_matches('/'));
        let boot_helpers = serde_json::to_string(include_str!("../../assets/cm_disk_boot.py"))
            .map_err(|_| super::failed("encoding disk boot helpers failed"))?;
        let program = format!(
            "import sys, types\ncm_disk_boot = types.ModuleType('cm_disk_boot')\nexec({boot_helpers}, cm_disk_boot.__dict__)\nsys.modules['cm_disk_boot'] = cm_disk_boot\n{}",
            include_str!("../../assets/cm-disk-identity.py"),
        );
        let script = format!(
            "python3 -c {} {}",
            cm_guest::quote(&program),
            cm_guest::quote(&disk),
        );
        let output = client
            .run(
                &script,
                RunOpts {
                    sudo: true,
                    timeout: INITIALIZE_LIMIT,
                    max_output: 64 * 1024,
                    on_line: None,
                },
            )
            .await?;
        if !output.status.is_success() || output.truncated {
            return Err(failure(&output.stdout));
        }
        Ok(output.stdout)
    }
    .await;
    vm.control.force_stop().await?;
    result
}

fn failure(output: &[u8]) -> InstanceError {
    let parsed = serde_json::from_slice::<serde_json::Value>(output).ok();
    let error = parsed
        .as_ref()
        .and_then(|value| value.get("error"))
        .and_then(serde_json::Value::as_str)
        .filter(|value| {
            value.len() <= 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                && [
                    include_str!("../../assets/cm-disk-identity.py"),
                    include_str!("../../assets/cm_disk_boot.py"),
                ]
                .iter()
                .any(|script| script.contains(&format!("\"{value}\"")))
        })
        .unwrap_or("disk_identity_failed");
    let tool = parsed
        .as_ref()
        .and_then(|value| value.get("tool"))
        .and_then(serde_json::Value::as_str)
        .filter(|value| {
            matches!(
                *value,
                "losetup"
                    | "sfdisk"
                    | "blockdev"
                    | "blkid"
                    | "e2fsck"
                    | "tune2fs"
                    | "fatlabel"
                    | "fsck.vfat"
                    | "mount"
                    | "umount"
                    | "sync"
                    | "grub-mkimage"
                    | "grub-editenv"
            )
        });
    InstanceError::GuestCommand {
        action: "initializing the new disk identity",
        detail: tool.map_or_else(|| error.to_owned(), |tool| format!("{error} ({tool})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_known_script_codes_and_tools() {
        let error = failure(br#"{"error":"filesystem_tool_failed","tool":"tune2fs"}"#);
        assert!(
            error
                .to_string()
                .contains("filesystem_tool_failed (tune2fs)")
        );
        for output in [
            &br#"{"error":"PRIVATE_CREDENTIAL","tool":"/private/secret"}"#[..],
            br#"{"error":"untrusted_error","tool":"arbitrary"}"#,
            b"not json",
        ] {
            assert!(
                failure(output)
                    .to_string()
                    .ends_with("disk_identity_failed")
            );
        }
    }
}
