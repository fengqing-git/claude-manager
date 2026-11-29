//! Planning the guest's mounts: the share root plus one bind per shared
//! folder at the same path as on the Mac.
//!
//! [`plan`] is pure: it compares what should be mounted with the guest's
//! mountinfo and returns a root shell script (or nothing when all is in place).

mod mountinfo;
mod session_files;
pub use session_files::SessionFile;

use std::collections::BTreeMap;

pub use self::mountinfo::{MountEntry, parse as parse_mountinfo};
use crate::client::GuestClient;
use crate::error::GuestError;
use crate::quote::quote;
use crate::run::RunOpts;

/// Where the virtio-fs share appears in the guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRoot {
    pub fs_type: String,
    pub source: String,
    pub path: String,
}

impl Default for ShareRoot {
    fn default() -> Self {
        Self {
            fs_type: "virtiofs".into(),
            source: "cm".into(),
            path: "/mnt/cm".into(),
        }
    }
}

/// The guest account that owns directories created below its home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOwner {
    pub uid: u32,
    pub user: String,
    pub home: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindMount {
    /// Share key, i.e. the directory under the share root.
    pub key: String,
    /// Identical to the folder's path on the Mac.
    pub target: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredMounts {
    pub root: ShareRoot,
    pub owner: MountOwner,
    pub binds: Vec<BindMount>,
    /// Share key of the cross-account conversation pool, bound over `~/.claude/projects`.
    pub sessions_key: Option<String>,
    pub session_files: Vec<SessionFile>,
}

/// Script that brings the guest to `desired`, or `None` when nothing has to change.
pub fn plan(desired: &DesiredMounts, mountinfo: &str) -> Result<Option<String>, GuestError> {
    validate(desired)?;
    let entries = mountinfo::parse(mountinfo)?;
    // Later lines are mounted on top of earlier ones at the same point.
    let mut top: BTreeMap<&str, &MountEntry> = BTreeMap::new();
    for entry in &entries {
        top.insert(entry.mount_point.as_str(), entry);
    }
    let mut wanted = desired.binds.clone();
    wanted.extend(session_files::binds(desired));
    if let Some(key) = &desired.sessions_key {
        wanted.push(BindMount {
            key: key.clone(),
            target: sessions_target(&desired.owner),
            read_only: false,
        });
    }
    // Parents before children when mounting.
    wanted.sort_by(|left, right| left.target.cmp(&right.target));

    let mut steps = root_steps(&desired.root, &top);
    steps.extend(removal_steps(desired, &top, &wanted));
    steps.extend(bind_steps(desired, &top, &wanted));
    if steps.is_empty() {
        return Ok(None);
    }
    let mut script = prelude(&desired.root);
    for step in steps {
        script.push_str(&step);
        script.push('\n');
    }
    script.push_str("exit $fail\n");
    Ok(Some(script))
}

fn is_share(root: &ShareRoot, entry: &MountEntry) -> bool {
    entry.fs_type == root.fs_type && entry.source == root.source
}

fn root_steps(root: &ShareRoot, top: &BTreeMap<&str, &MountEntry>) -> Vec<String> {
    let is_mounted = top
        .get(root.path.as_str())
        .is_some_and(|entry| is_share(root, entry) && entry.root == "/");
    if is_mounted {
        return Vec::new();
    }
    if root.fs_type == "fuse.sshfs" && root.source == "cm:/" {
        return vec![format!(
            "i=0; while ! findmnt -rn -t fuse.sshfs -S 'cm:/' --target {path} >/dev/null; do i=$((i+1)); [ \"$i\" -le 100 ] || exit 1; sleep 0.1; done",
            path = quote(&root.path)
        )];
    }
    vec![format!(
        "mountpoint -q {path} || {{ install -d -m 0755 {path} && mount -t {fs} {source} {path}; }} || exit 1",
        path = quote(&root.path),
        fs = quote(&root.fs_type),
        source = quote(&root.source),
    )]
}

/// Unbinds share mounts nobody wants any more, deepest first.
fn removal_steps(
    desired: &DesiredMounts,
    top: &BTreeMap<&str, &MountEntry>,
    wanted: &[BindMount],
) -> Vec<String> {
    let sessions = sessions_target(&desired.owner);
    let mut steps = Vec::new();
    for (mount_point, entry) in top.iter().rev() {
        let is_stale = is_share(&desired.root, entry)
            && *mount_point != desired.root.path
            && !wanted.iter().any(|bind| bind.target == *mount_point);
        if !is_stale {
            continue;
        }
        if let Some(source) = session_files::source_at_target(desired, mount_point) {
            steps.push(session_files::removal_step(desired, &source, mount_point));
        } else if entry.root.starts_with("/sessions-projects/") {
            steps.push(session_files::removal_step(
                desired,
                &entry.root,
                mount_point,
            ));
        } else {
            steps.push(format!("cm_unbind {}", quote(mount_point)));
            if *mount_point != sessions {
                steps.push(prune_step(mount_point, &desired.owner.home));
            }
        }
    }
    steps
}

fn bind_steps(
    desired: &DesiredMounts,
    top: &BTreeMap<&str, &MountEntry>,
    wanted: &[BindMount],
) -> Vec<String> {
    let mut steps = Vec::new();
    for bind in wanted {
        let source_root = format!("/{}", bind.key);
        let existing = top
            .get(bind.target.as_str())
            .filter(|entry| is_share(&desired.root, entry));
        if let Some(entry) = existing {
            if entry.root == source_root {
                if entry.is_read_only != bind.read_only {
                    let target = quote(&bind.target);
                    // A folder that should be read-only but cannot be made so is unmounted.
                    let on_failure = if bind.read_only {
                        format!("{{ cm_unbind {target}; fail=1; }}")
                    } else {
                        "fail=1".to_owned()
                    };
                    steps.push(format!(
                        "mount -o remount,bind,{} {target} || {on_failure}",
                        mode(bind.read_only),
                    ));
                }
                continue;
            }
            if let Some(source) = session_files::source_at_target(desired, &bind.target) {
                steps.push(session_files::removal_step(desired, &source, &bind.target));
            } else if entry.root.starts_with("/sessions-projects/") {
                steps.push(session_files::removal_step(
                    desired,
                    &entry.root,
                    &bind.target,
                ));
            } else {
                steps.push(format!("cm_unbind {}", quote(&bind.target)));
            }
        }
        if session_files::is_file(bind) {
            steps.push(session_files::mount_step(desired, bind));
            continue;
        }
        steps.extend(parent_steps(&bind.target, &desired.owner));
        if desired.sessions_key.as_ref() == Some(&bind.key) && bind.key != "sessions-projects" {
            steps.push(migrate_sessions_step(desired, &bind.key));
        }
        steps.push(format!(
            "cm_bind {} {} {}",
            quote(&bind.key),
            quote(&bind.target),
            mode(bind.read_only)
        ));
    }
    steps
}

fn mode(read_only: bool) -> &'static str {
    if read_only { "ro" } else { "rw" }
}

/// Reads the guest's mounts, plans, and runs the plan as root.
pub async fn apply(client: &GuestClient, desired: &DesiredMounts) -> Result<(), GuestError> {
    let mountinfo = client
        .run("cat /proc/self/mountinfo", RunOpts::default())
        .await?;
    if !mountinfo.status.is_success() {
        return Err(GuestError::invalid("mountinfo", mountinfo.stderr_text()));
    }
    let Some(script) = plan(desired, &mountinfo.stdout_text())? else {
        return Ok(());
    };
    let output = client.run(&script, RunOpts::sudo()).await?;
    if output.status.is_success() {
        // Steps that left something as it was say why without failing the whole update.
        let said = output.stderr_text();
        if !said.trim().is_empty() {
            tracing::warn!(said = %said.trim(), "shared mounts were updated with warnings");
        }
        Ok(())
    } else {
        Err(GuestError::invalid("mount result", output.stderr_text()))
    }
}

fn prelude(root: &ShareRoot) -> String {
    format!(
        r#"set -u
fail=0
share_root={root}
cm_wait() {{
    i=0
    while [ ! -d "$share_root/$1" ]; do
        i=$((i + 1))
        if [ "$i" -gt 40 ]; then
            echo "cm: shared folder $1 is not available" >&2
            return 1
        fi
        sleep 0.05
    done
}}
cm_bind() {{
    cm_wait "$1" || {{ fail=1; return; }}
    mount --bind "$share_root/$1" "$2" || {{ fail=1; return; }}
    if [ "$3" = ro ]; then
        mount -o remount,bind,ro "$2" || {{ cm_unbind "$2"; fail=1; }}
    fi
}}
cm_unbind() {{
    umount "$1" 2>/dev/null || umount -l "$1" || fail=1
}}
"#,
        root = quote(&root.path)
    )
}

/// Creates missing directories on the way to `target`: below the home they
/// belong to the user, elsewhere to root.
fn parent_steps(target: &str, owner: &MountOwner) -> Vec<String> {
    ancestors_and_self(target)
        .into_iter()
        .map(|path| {
            let quoted = quote(&path);
            if is_below(&path, &owner.home) {
                // `user:` (not a numeric uid) also selects the user's login group.
                format!(
                    "[ -d {quoted} ] || {{ install -d -m 0755 {quoted} && chown {user}: {quoted}; }} || fail=1",
                    user = quote(&owner.user)
                )
            } else {
                format!("[ -d {quoted} ] || install -d -m 0755 {quoted} || fail=1")
            }
        })
        .collect()
}

/// The first time sharing is enabled, local conversations are copied into the
/// pool; a marker keeps later boots from resurrecting deleted ones. Only the
/// entries are copied: the pool is a share root whose own times Linux may not
/// change, so `cp -a` of the folder itself fails with EPERM.
fn migrate_sessions_step(desired: &DesiredMounts, key: &str) -> String {
    if key == CONVERSATIONS_KEY {
        return migrate_conversations_step(desired, key);
    }
    let owner = &desired.owner;
    let marker = format!("{}/.claude/.cm-sessions-migrated", owner.home);
    format!(
        "[ -e {marker} ] || {{ cm_wait {key} && runuser -u {user} -- find {target} -mindepth 1 -maxdepth 1 -exec cp -an -t \"$share_root\"/{key}/ {{}} + && runuser -u {user} -- touch {marker}; }} || fail=1",
        marker = quote(&marker),
        key = quote(key),
        user = quote(&owner.user),
        target = quote(&sessions_target(owner)),
    )
}

/// The conversation view's share key: the account's own projects plus the library's.
pub const CONVERSATIONS_KEY: &str = "conversations";

/// Below the user's home: how the last move of the disk history into the view went, as the
/// helper's JSON summary (`failed` files, `complete`, or an `error`).
pub const CONVERSATIONS_MIGRATION_REPORT: &str = ".claude/.cm-conversations-migration.json";

/// Keeps the Linux disk's own `~/.claude/projects` reachable beside the view and copies it in
/// the background, so a large history never holds up mounting. Done once, then a marker says
/// so; an interrupted copy (Linux stopped) starts over and completes what was half copied.
/// The side mount is private: on a shared root the view mounted over `projects` would otherwise
/// cover it too, and unmounting it afterwards would take the view away.
fn migrate_conversations_step(desired: &DesiredMounts, key: &str) -> String {
    let owner = &desired.owner;
    let marker = format!("{}/.claude/.cm-conversations-migrated", owner.home);
    let side = format!("{}/.claude/.cm-native-projects", owner.home);
    let report = format!("{}/{CONVERSATIONS_MIGRATION_REPORT}", owner.home);
    format!(
        "[ -e {marker} ] || mountpoint -q {side} || {{ cm_wait {key} && runuser -u {user} -- mkdir -p {side} && mount --bind {target} {side} && mount --make-private {side} && setsid -f sh -c 'runuser -u \"$1\" -- python3 {helper} \"$2\" \"$3\" \"$4\" \"$5\" >/dev/null 2>&1; umount \"$2\" && rmdir \"$2\"' cm-migrate {user} {side} \"$share_root\"/{key} {marker} {report} </dev/null >/dev/null 2>&1; }} || fail=1",
        marker = quote(&marker),
        report = quote(&report),
        side = quote(&side),
        key = quote(key),
        user = quote(&owner.user),
        target = quote(&sessions_target(owner)),
        helper = crate::assets::CONVERSATIONS_MIGRATE,
    )
}

/// Removes now-empty mount points, walking up but never past the home directory.
fn prune_step(target: &str, home: &str) -> String {
    let chain: Vec<String> = ancestors_and_self(target)
        .into_iter()
        .rev()
        .take_while(|path| is_below(path, home))
        .map(|path| format!("rmdir {} 2>/dev/null", quote(&path)))
        .collect();
    if chain.is_empty() {
        format!("rmdir {} 2>/dev/null || true", quote(target))
    } else {
        format!("{{ {}; }} || true", chain.join(" && "))
    }
}

fn sessions_target(owner: &MountOwner) -> String {
    format!("{}/.claude/projects", owner.home)
}

/// `/a/b/c` → [`/a`, `/a/b`, `/a/b/c`].
fn ancestors_and_self(path: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut current = String::new();
    for component in path.split('/').filter(|component| !component.is_empty()) {
        current.push('/');
        current.push_str(component);
        paths.push(current.clone());
    }
    paths
}

fn is_below(path: &str, home: &str) -> bool {
    path.strip_prefix(home)
        .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
}

fn validate(desired: &DesiredMounts) -> Result<(), GuestError> {
    if desired
        .session_files
        .iter()
        .any(|session| !session_files::valid(session))
    {
        return Err(GuestError::invalid(
            "session files",
            "invalid project or file name",
        ));
    }
    for path in [&desired.root.path, &desired.owner.home] {
        validate_path(path)?;
    }
    let keys = desired
        .binds
        .iter()
        .map(|bind| &bind.key)
        .chain(desired.sessions_key.as_ref());
    for key in keys {
        let is_valid = (1..=32).contains(&key.len())
            && key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !is_valid {
            return Err(GuestError::invalid("share key", key.clone()));
        }
    }
    for bind in &desired.binds {
        validate_path(&bind.target)?;
        if bind.target == desired.root.path
            || is_below(&bind.target, &desired.root.path)
            || bind.target == desired.owner.home
            || is_below(&desired.owner.home, &bind.target)
        {
            return Err(GuestError::invalid("bind target", bind.target.clone()));
        }
    }
    let mut targets: Vec<&str> = desired
        .binds
        .iter()
        .map(|bind| bind.target.as_str())
        .collect();
    targets.sort_unstable();
    if targets.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(GuestError::invalid("bind targets", "duplicate target"));
    }
    Ok(())
}

/// Absolute, normalised, and free of characters a mount table cannot carry.
fn validate_path(path: &str) -> Result<(), GuestError> {
    let is_valid = path.starts_with('/')
        && path.len() > 1
        && !path.ends_with('/')
        && !path.contains(['\n', '\0'])
        && path
            .split('/')
            .skip(1)
            .all(|component| !component.is_empty() && component != "." && component != "..");
    if is_valid {
        Ok(())
    } else {
        Err(GuestError::invalid("guest path", path))
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Runs the mount scripts with /bin/sh; nothing to leak.
mod tests;
