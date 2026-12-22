//! Turns a [`ShareSet`] into the helper's share list, validating it on the way.

use std::path::{Path, PathBuf};

use cm_vmhelper::protocol::{ConversationConfig, ShareConfig};

use super::config::absolute_utf8;
use super::folder_looks::FolderLooks;
use crate::error::VmError;
use crate::spec::{ConversationView, ShareSet, SharedDir};

/// Shared folders must already be canonical: the guest mounts each one at exactly this path,
/// so silently resolving symlinks here would move it.
///
/// Those the helper keeps open from `exposed` are not looked at again. Their disk may have
/// stopped answering, and that must not hold up a change to the others.
pub(crate) async fn share_configs(
    shares: &ShareSet,
    exposed: &ShareSet,
    looks: &FolderLooks,
) -> Result<Vec<ShareConfig>, VmError> {
    let configs = shares
        .0
        .iter()
        .map(|(key, dir)| {
            Ok(ShareConfig {
                key: key.as_str().to_owned(),
                path: folder_path(&dir.host_path)?,
                read_only: dir.read_only,
                conversations: dir.conversations.as_ref().map(view_config).transpose()?,
            })
        })
        .collect::<Result<Vec<_>, VmError>>()?;
    looks.check(new_folders(shares, exposed)).await?;
    Ok(configs)
}

/// Leaves in `exposed` what the helper keeps when it is asked for `shares`. That is certain even
/// if it then fails: it withdraws first, and only after that opens what is new.
pub(crate) fn retain_kept(exposed: &mut ShareSet, shares: &ShareSet) {
    exposed.0.retain(|key, current| {
        shares
            .0
            .get(key)
            .is_some_and(|wanted| is_kept(current, wanted))
    });
}

/// Whether the helper goes from `current` to `wanted` with the folders it has open. When anything
/// compared here changes, it withdraws the share and opens all of its folders again.
fn is_kept(current: &SharedDir, wanted: &SharedDir) -> bool {
    current.host_path == wanted.host_path
        && current.read_only == wanted.read_only
        && library(current) == library(wanted)
}

fn library(dir: &SharedDir) -> Option<&Path> {
    dir.conversations
        .as_ref()
        .map(|view| view.library.as_path())
}

/// The folders of `shares` to look at: all but those of the shares the helper keeps.
fn new_folders(shares: &ShareSet, exposed: &ShareSet) -> Vec<PathBuf> {
    let mut new = Vec::new();
    for (key, dir) in &shares.0 {
        let kept = exposed
            .0
            .get(key)
            .filter(|current| is_kept(current, dir))
            .map(folders)
            .unwrap_or_default();
        new.extend(
            folders(dir)
                .into_iter()
                .filter(|folder| !kept.contains(folder))
                .map(Path::to_path_buf),
        );
    }
    new
}

/// Every folder a share needs: its own, and for a conversation view the library and the one that
/// holds the origin log.
fn folders(dir: &SharedDir) -> Vec<&Path> {
    let mut folders = vec![dir.host_path.as_path()];
    if let Some(view) = &dir.conversations {
        folders.push(&view.library);
        folders.extend(view.origin_log.parent());
    }
    folders
}

/// The helper opens the library like a shared folder, and appends to the origin log without
/// following a symlink in its last component; the folder holding the log must be canonical too.
fn view_config(view: &ConversationView) -> Result<ConversationConfig, VmError> {
    let library = folder_path(&view.library)?;
    let origin_log = absolute_utf8(&view.origin_log)?;
    let parent = view
        .origin_log
        .parent()
        .filter(|_| view.origin_log.file_name().is_some())
        .ok_or_else(|| VmError::InvalidSpec(format!("origin log {origin_log:?}")))?;
    folder_path(parent)?;
    Ok(ConversationConfig {
        library,
        rules: view.rules.clone(),
        origin_log,
        account: view.account.clone(),
    })
}

fn folder_path(path: &Path) -> Result<String, VmError> {
    let text = absolute_utf8(path)?;
    if text.contains('\n') {
        return Err(VmError::InvalidSpec(format!("shared folder {text:?}")));
    }
    Ok(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::spec::ShareKey;

    /// As for a launch, when nothing is exposed yet.
    async fn launch_configs(shares: ShareSet) -> Result<Vec<ShareConfig>, VmError> {
        share_configs(&shares, &ShareSet::default(), &FolderLooks::default()).await
    }

    #[tokio::test]
    async fn a_shared_folder_must_be_canonical() {
        let directory = tempfile::tempdir().unwrap();
        let canonical = std::fs::canonicalize(directory.path()).unwrap();
        let mut good = BTreeMap::new();
        good.insert(
            ShareKey::new("p-1").unwrap(),
            SharedDir {
                host_path: canonical.clone(),
                read_only: true,
                conversations: None,
            },
        );
        let configs = launch_configs(ShareSet(good)).await.unwrap();
        assert_eq!(configs[0].key, "p-1");
        assert!(configs[0].read_only);

        let link = canonical.join("link");
        std::os::unix::fs::symlink(&canonical, &link).unwrap();
        let mut bad = BTreeMap::new();
        bad.insert(
            ShareKey::new("p-2").unwrap(),
            SharedDir {
                host_path: link,
                read_only: false,
                conversations: None,
            },
        );
        assert!(launch_configs(ShareSet(bad)).await.is_err());
    }

    #[tokio::test]
    async fn a_conversation_view_carries_its_library_rules_and_origin_log() {
        let directory = tempfile::tempdir().unwrap();
        let canonical = std::fs::canonicalize(directory.path()).unwrap();
        for name in ["own", "library", "state"] {
            std::fs::create_dir(canonical.join(name)).unwrap();
        }
        let rules = cm_conversations::Rules::new(vec![cm_conversations::Folder::new("/x", "/x")]);
        let view_of = |library: PathBuf, origin_log: PathBuf| {
            let mut shares = BTreeMap::new();
            shares.insert(
                ShareKey::new("conversations").unwrap(),
                SharedDir {
                    host_path: canonical.join("own"),
                    read_only: false,
                    conversations: Some(ConversationView {
                        library,
                        rules: rules.clone(),
                        origin_log,
                        account: "a-1".into(),
                    }),
                },
            );
            launch_configs(ShareSet(shares))
        };

        let configs = view_of(
            canonical.join("library"),
            canonical.join("state/origins.jsonl"),
        )
        .await
        .unwrap();
        assert_eq!(configs[0].path, canonical.join("own").to_str().unwrap());
        let view = configs[0].conversations.as_ref().unwrap();
        assert_eq!(view.library, canonical.join("library").to_str().unwrap());
        assert_eq!(view.rules, rules);
        assert_eq!(view.account, "a-1");
        assert!(view.origin_log.ends_with("state/origins.jsonl"));

        let link = canonical.join("link");
        std::os::unix::fs::symlink(canonical.join("library"), &link).unwrap();
        for (library, origin_log) in [
            (link.clone(), canonical.join("state/origins.jsonl")),
            (canonical.join("missing"), canonical.join("state/o.jsonl")),
            (canonical.join("library"), link.join("origins.jsonl")),
            (canonical.join("library"), canonical.join("no/o.jsonl")),
            (canonical.join("library"), "origins.jsonl".into()),
        ] {
            let refused = view_of(library.clone(), origin_log.clone()).await;
            assert!(refused.is_err(), "{library:?} {origin_log:?}");
        }
    }

    #[test]
    fn a_share_the_helper_opens_again_is_looked_at_again() {
        let view = |own: &str, read_only: bool, library: &str, origin_log: &str| {
            let dir = SharedDir {
                host_path: own.into(),
                read_only,
                conversations: Some(ConversationView {
                    library: library.into(),
                    rules: cm_conversations::Rules::default(),
                    origin_log: origin_log.into(),
                    account: "a-1".into(),
                }),
            };
            ShareSet(BTreeMap::from([(ShareKey::new("c").unwrap(), dir)]))
        };
        let exposed = view("/own", false, "/library", "/state/log");
        assert!(new_folders(&exposed, &exposed).is_empty());
        let kept = view("/own", false, "/library", "/moved/log");
        assert_eq!(new_folders(&kept, &exposed), [Path::new("/moved")]);
        for opened_again in [
            view("/other", false, "/library", "/state/log"),
            view("/own", true, "/library", "/state/log"),
            view("/own", false, "/other", "/state/log"),
        ] {
            assert_eq!(new_folders(&opened_again, &exposed).len(), 3);
            let mut certain = exposed.clone();
            retain_kept(&mut certain, &opened_again);
            assert_eq!(certain, ShareSet::default(), "{opened_again:?}");
        }
    }
}
