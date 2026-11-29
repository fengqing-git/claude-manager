use super::*;
use serde_json::json;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("package")).unwrap();
    let node = if cfg!(windows) { "node.exe" } else { "node" };
    let mut entries = Vec::new();
    for (name, body) in [
        (node, "fixture executable"),
        ("cm-entry.mjs", "fixture transport"),
        ("package/package.json", "{}"),
    ] {
        let bytes = body.as_bytes();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        entries.push(json!({"path":name,"size":bytes.len(),"sha256":Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>()}));
    }
    fs::write(dir.path().join("manifest.json"),json!({"v":1,"platform":if cfg!(windows){"windows-x64"}else{"macos-arm64"},"node_version":"22.23.4","package_version":"1.12.0","files":entries}).to_string()).unwrap();
    dir
}

#[test]
fn runtime_inventory_rejects_tampering_and_unlisted_module_files() {
    let dir = fixture();
    assert!(Bundle::load(dir.path(), None).is_ok());
    fs::write(
        dir.path().join("package/injected.mjs"),
        b"not in signed inventory",
    )
    .unwrap();
    assert!(Bundle::load(dir.path(), None).is_err());
    fs::remove_file(dir.path().join("package/injected.mjs")).unwrap();
    fs::write(dir.path().join("cm-entry.mjs"), b"modified transport").unwrap();
    assert!(Bundle::load(dir.path(), None).is_err());
}

#[test]
fn runtime_inventory_cannot_escape_into_another_accounts_files() {
    let dir = fixture();
    let path = dir.path().join("manifest.json");
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["files"][0]["path"] = json!("../another-account/token");
    fs::write(&path, value.to_string()).unwrap();
    assert!(Bundle::load(dir.path(), None).is_err());
}

#[cfg(unix)]
#[test]
fn runtime_inventory_refuses_symlinks_even_when_the_target_matches() {
    let dir = fixture();
    let path = dir.path().join("cm-entry.mjs");
    let saved = dir.path().join("preserved");
    fs::rename(&path, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &path).unwrap();
    assert!(Bundle::load(dir.path(), None).is_err());
}

#[test]
fn runtime_inventory_must_match_the_signed_manifest_even_if_its_own_hashes_match() {
    let dir = fixture();
    let path = dir.path().join("manifest.json");
    let trusted = fs::read(&path).unwrap();
    assert!(Bundle::load(dir.path(), Some(&trusted)).is_ok());
    let mut manifest: serde_json::Value = serde_json::from_slice(&trusted).unwrap();
    let content = b"substituted script with a self-consistent inventory";
    fs::write(dir.path().join("cm-entry.mjs"), content).unwrap();
    let entry = manifest["files"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["path"] == "cm-entry.mjs")
        .unwrap();
    entry["size"] = json!(content.len());
    entry["sha256"] = json!(
        Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    fs::write(&path, manifest.to_string()).unwrap();
    assert!(Bundle::load(dir.path(), None).is_ok());
    assert!(Bundle::load(dir.path(), Some(&trusted)).is_err());
}
