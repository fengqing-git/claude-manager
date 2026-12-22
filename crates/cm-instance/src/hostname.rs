//! The guest's host name.
//!
//! New accounts get one written into their seed. Accounts created before host names were
//! chosen are called `cm-claude2`, `cm-claude3`, … which is a fleet signature in every log,
//! prompt and `ps` output; the first boot after the update renames them once and remembers it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};

use crate::error::{InstanceError, Result, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::store::InstanceRecord;

const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

/// Renames Linux if the account record has no host name yet. Failures here never stop a
/// boot: the machine keeps working under its old name.
pub(crate) async fn ensure(
    inner: &Arc<Inner>,
    machine: &Machine,
    client: &GuestClient,
) -> Result<bool> {
    let path = inner.dir().record();
    let load_path = path.clone();
    let record = tokio::task::spawn_blocking(move || InstanceRecord::load(&load_path))
        .await
        .map_err(InstanceError::join("reading the account record"))??
        .ok_or(InstanceError::NotCreated)?;
    if record.hostname.is_some() {
        return Ok(false);
    }
    let hardware = inner.settings.lock().hardware.clone();
    let instances = inner.paths.instances.clone();
    // Linux users of accounts this old are named after the host account; a host name built
    // from that would put the owner's name in every prompt, so it uses a first name instead.
    let user = record.guest_user.name.clone();
    let name = tokio::task::spawn_blocking(move || {
        let mut seed = [0u8; 32];
        for chunk in seed.chunks_mut(16) {
            chunk.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        }
        let person = cm_vm::seed::names::pick(&seed, &[user]);
        cm_vm::seed::hostname::generate(&hardware, &person, &seed, &used_hostnames(&instances))
    })
    .await
    .map_err(InstanceError::join("choosing the host name"))?;

    let output = client
        .run(
            &script(&name),
            RunOpts {
                sudo: true,
                timeout: SCRIPT_TIMEOUT,
                ..RunOpts::default()
            },
        )
        .await?;
    match &output.status {
        ExitStatus::Code(0) => {}
        status => {
            return Err(InstanceError::GuestCommand {
                action: "naming this Linux machine",
                detail: format!("{status:?}: {}", excerpt(&output.stderr_text())),
            });
        }
    }

    let mut record = record;
    record.hostname = Some(name.clone());
    let save_path = path;
    tokio::task::spawn_blocking(move || record.save(&save_path))
        .await
        .map_err(InstanceError::join("saving the account record"))??;
    tracing::info!(instance = %inner.spec.id, hostname = %name, "named this Linux machine");
    let _ = machine;
    Ok(true)
}

/// Bytes are already limited to `[a-z0-9-]` by the generator, but the value is quoted anyway.
fn script(name: &str) -> String {
    format!(
        "set -eu\n\
         name='{name}'\n\
         current=$(cat /proc/sys/kernel/hostname 2>/dev/null || true)\n\
         if [ \"$current\" != \"$name\" ]; then\n\
           if command -v hostnamectl >/dev/null 2>&1; then\n\
             hostnamectl set-hostname \"$name\"\n\
           else\n\
             printf '%s\\n' \"$name\" > /etc/hostname\n\
             hostname \"$name\"\n\
           fi\n\
           if [ -f /etc/hosts ]; then\n\
             if grep -q '^127\\.0\\.1\\.1' /etc/hosts; then\n\
               sed -i \"s|^127\\.0\\.1\\.1.*|127.0.1.1\\t$name|\" /etc/hosts\n\
             else\n\
               printf '127.0.1.1\\t%s\\n' \"$name\" >> /etc/hosts\n\
             fi\n\
           fi\n\
         fi\n"
    )
}

/// Names sibling accounts already recorded; unreadable records are skipped.
fn used_hostnames(instances: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(instances) else {
        return names;
    };
    for entry in entries.flatten() {
        if let Ok(Some(record)) = InstanceRecord::load(&entry.path().join("instance.json"))
            && let Some(name) = record.hostname
        {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_only_touches_a_name_the_generator_could_produce() {
        let text = script("zoe-laptop");
        assert!(text.contains("hostnamectl set-hostname"));
        assert!(text.contains("127.0.1.1"));
        assert!(text.contains("name='zoe-laptop'"));
    }
}
