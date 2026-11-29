//! Turns a [`ShareSet`] into the helper's share list, validating it on the way.

use std::path::Path;

use cm_vmhelper::protocol::{ConversationConfig, ShareConfig};

use super::config::absolute_utf8;
use crate::error::VmError;
use crate::spec::{ConversationView, ShareSet};

/// Shared folders must already be canonical: the guest mounts each one at exactly this path,
/// so silently resolving symlinks here would move it.
pub(crate) fn share_configs(shares: &ShareSet) -> Result<Vec<ShareConfig>, VmError> {
    shares
        .0
        .iter()
        .map(|(key, dir)| {
            Ok(ShareConfig {
                key: key.as_str().to_owned(),
                path: canonical_directory(&dir.host_path)?,
                read_only: dir.read_only,
                conversations: dir.conversations.as_ref().map(view_config).transpose()?,
            })
        })
        .collect()
}

/// The helper opens the library like a shared folder, and appends to the origin log without
/// following a symlink in its last component; the folder holding the log must be canonical too.
fn view_config(view: &ConversationView) -> Result<ConversationConfig, VmError> {
    let library = canonical_directory(&view.library)?;
    let origin_log = absolute_utf8(&view.origin_log)?;
    let parent = view
        .origin_log
        .parent()
        .filter(|_| view.origin_log.file_name().is_some())
        .ok_or_else(|| VmError::InvalidSpec(format!("origin log {origin_log:?}")))?;
    canonical_directory(parent)?;
    Ok(ConversationConfig {
        library,
        rules: view.rules.clone(),
        origin_log,
        account: view.account.clone(),
    })
}

fn canonical_directory(path: &Path) -> Result<String, VmError> {
    let text = absolute_utf8(path)?;
    if text.contains('\n') {
        return Err(VmError::InvalidSpec(format!("shared folder {text:?}")));
    }
    let canonical =
        std::fs::canonicalize(path).map_err(VmError::io("resolving a shared folder"))?;
    if canonical != path || !canonical.is_dir() {
        return Err(VmError::InvalidSpec(format!(
            "shared folder {text} is not a canonical directory"
        )));
    }
    Ok(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;
    use crate::spec::{ShareKey, SharedDir};

    #[test]
    fn a_shared_folder_must_be_canonical() {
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
        let configs = share_configs(&ShareSet(good)).unwrap();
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
        assert!(share_configs(&ShareSet(bad)).is_err());
    }

    #[test]
    fn a_conversation_view_carries_its_library_rules_and_origin_log() {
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
            share_configs(&ShareSet(shares))
        };

        let configs = view_of(
            canonical.join("library"),
            canonical.join("state/origins.jsonl"),
        )
        .unwrap();
        assert_eq!(configs[0].path, canonical.join("own").to_str().unwrap());
        let view = configs[0].conversations.as_ref().unwrap();
        assert_eq!(view.library, canonical.join("library").to_str().unwrap());
        assert_eq!(view.rules, rules);
        assert_eq!(view.account, "a-1");
        assert!(view.origin_log.ends_with("state/origins.jsonl"));

        let link = canonical.join("link");
        std::os::unix::fs::symlink(canonical.join("library"), &link).unwrap();
        assert!(view_of(link.clone(), canonical.join("state/origins.jsonl")).is_err());
        assert!(view_of(canonical.join("missing"), canonical.join("state/o.jsonl")).is_err());
        assert!(view_of(canonical.join("library"), link.join("origins.jsonl")).is_err());
        assert!(view_of(canonical.join("library"), canonical.join("no/o.jsonl")).is_err());
        assert!(view_of(canonical.join("library"), "origins.jsonl".into()).is_err());
    }
}
