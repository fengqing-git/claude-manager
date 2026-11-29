use super::*;

#[test]
fn disabling_one_account_cancels_only_its_connections_and_rejects_old_leases() {
    let service = Service::new(PathBuf::from("/fixture/instances"));
    let first = InstanceId::generate();
    let second = InstanceId::generate();
    let a = CancellationToken::new();
    let b = CancellationToken::new();
    let first_epoch = service.epoch(first);
    let _a = service.connected(first, first_epoch, a.clone()).unwrap();
    let _b = service
        .connected(second, service.epoch(second), b.clone())
        .unwrap();
    service.stop(first);
    assert!(a.is_cancelled());
    assert!(!b.is_cancelled());
    assert!(
        service
            .connected(first, first_epoch, CancellationToken::new())
            .is_none()
    );
    assert!(
        service
            .connected(first, service.epoch(first), CancellationToken::new())
            .is_some()
    );
}

#[test]
fn built_in_browser_uses_a_distinct_namespace_from_existing_custom_servers() {
    let service = Service::new(PathBuf::from("/fixture/instances"));
    let entry = service.discovered();
    assert_eq!(entry.id, "builtin:chrome-devtools");
    assert_eq!(entry.name, "cm-chrome-devtools");
    assert_eq!(entry.scope, Scope::BuiltIn);
    assert_ne!(entry.name, "chrome-devtools");
    assert_ne!(ALLOW_RULE, super::super::builtin::ALLOW_RULE);
}

#[test]
fn node_permission_paths_cannot_add_an_unintended_root_or_wildcard() {
    for path in [
        "/safe,/another",
        "/safe/*",
        "/safe/?",
        "relative",
        "/safe\n/another",
    ] {
        assert!(permission_path(Path::new(path)).is_err());
    }
}

#[test]
fn launch_snapshot_contains_exactly_the_roots_given_to_node() {
    let temporary = tempfile::tempdir().unwrap();
    let valid = temporary.path().join("shared");
    let replaced = temporary.path().join("replaced");
    std::fs::create_dir(&valid).unwrap();
    std::fs::create_dir(&replaced).unwrap();
    let folder = |path: &Path| {
        let info = cm_platform::inspect_folder(path).unwrap();
        Folder {
            id: cm_model::FolderId::generate(),
            path: info.path,
            identity: info.identity,
            created_at: jiff::Timestamp::now(),
        }
    };
    let valid = folder(&valid);
    let stale = folder(&replaced);
    std::fs::rename(&replaced, temporary.path().join("preserved")).unwrap();
    std::fs::create_dir(&replaced).unwrap();
    let service = Service::new(temporary.path().join("instances"));
    let runtime = temporary.path().join("runtime");
    let (launch, roots) = service
        .launch_bundle(
            InstanceId::generate(),
            &[valid.clone(), stale],
            &Environment::default(),
            bundle::Bundle {
                root: runtime.clone(),
                node: runtime.join("node"),
                entry: runtime.join("cm-entry.mjs"),
            },
        )
        .unwrap();
    assert_eq!(roots, vec![valid.clone()]);
    let index = launch
        .args
        .iter()
        .position(|arg| arg == "--roots-json")
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&launch.args[index + 1]).unwrap(),
        vec![valid.path]
    );
}

#[cfg(windows)]
#[test]
fn node_permission_paths_support_canonical_local_disks_without_allowing_network_paths() {
    assert_eq!(
        permission_path(Path::new(r"\\?\D:\Claude Manager\instances")).unwrap(),
        Path::new(r"D:\Claude Manager\instances")
    );
    for path in [
        r"\\server\share",
        r"\\?\UNC\server\share",
        r"\\.\pipe\browser",
        r"D:\shared,*",
    ] {
        assert!(permission_path(Path::new(path)).is_err());
    }
}
