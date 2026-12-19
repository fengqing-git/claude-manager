use std::fs;
use std::path::Path;

use cm_model::InstanceId;

use super::super::{commit, files};
use super::destination;

/// An import an older version left in its journal with an account browser key.
pub(super) fn pending(data: &Path, id: InstanceId, created: bool) -> std::path::PathBuf {
    let root = data.join("account-archive-staging");
    files::make_directory(&root).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(root)
        .unwrap()
        .keep();
    let account = stage.join("account");
    files::make_directory(&account).unwrap();
    fs::write(account.join("preserved"), b"incomplete fixture import").unwrap();
    let identity = files::directory_identity(&account).unwrap();
    fs::write(stage.join("journal.json"), serde_json::to_vec(&serde_json::json!({
        "schema":2,"account":id,"proxy":null,"directory":identity,"browser_key":"5e".repeat(32),"browser_key_id":uuid::Uuid::now_v7(),"browser_key_created":created
    })).unwrap()).unwrap();
    files::rename_exclusive(&account, &data.join("instances").join(id.to_string())).unwrap();
    stage
}

#[test]
fn journal_v2_recovery_removes_the_uncommitted_files() {
    for created in [true, false] {
        let (data, store, secrets) = destination();
        let id = InstanceId::generate();
        let stage = pending(data.path(), id, created);
        commit::recover(&store, &secrets, data.path()).unwrap();
        assert!(!data.path().join("instances").join(id.to_string()).exists());
        assert!(!stage.exists());
    }
}
