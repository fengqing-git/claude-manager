//! Account copies and Antigravity: that of an account with neither Claude nor Codex has a schema
//! which older Apps refuse, and with every import it is written down that somebody has to sign in
//! once more.

use cm_model::Provider;
use cm_platform::MemoryStore;
use cm_store::{ProviderAccountRecord, Store};

use super::error::ArchiveError;
use super::format::{Manifest, schema_without_claude};
use super::{codex_tests, commit, tests};

/// A copy, without Linux, of an account that has these and Antigravity.
fn copy(has_claude: bool, has_codex: bool) -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = codex_tests::copy(has_claude, has_codex);
    manifest.instance.has_antigravity = true;
    manifest.schema = schema_without_claude(&manifest.instance).unwrap_or(3);
    (source, manifest)
}

#[test]
fn only_a_copy_with_neither_claude_nor_codex_is_refused_by_older_apps() {
    for (has_claude, has_codex, schema) in [
        (true, false, 3),
        (true, true, 3),
        (false, true, 6),
        (false, false, 7),
    ] {
        let (_source, copy) = copy(has_claude, has_codex);
        let json = serde_json::to_value(&copy).unwrap();
        assert_eq!(json["schema"], schema);
        let read: Manifest = serde_json::from_value(json).unwrap();
        read.validate().unwrap();
        let summary = read.summary();
        assert_eq!(
            (
                summary.has_claude,
                summary.has_codex,
                summary.has_antigravity
            ),
            (has_claude, has_codex, true)
        );
    }
}

#[test]
fn the_schema_and_what_the_account_has_agree() {
    let refused = |has_claude, has_codex, schema| {
        let (_source, mut copy) = copy(has_claude, has_codex);
        copy.schema = schema;
        copy.validate().err()
    };
    for (has_claude, has_codex, schema) in [
        (true, false, 7),
        (true, true, 7),
        (false, true, 7),
        (false, false, 8),
    ] {
        let newer = refused(has_claude, has_codex, schema);
        assert!(matches!(newer, Some(ArchiveError::Platform)), "{newer:?}");
    }
    for schema in 3..=6 {
        let odd = refused(false, false, schema);
        assert!(matches!(odd, Some(ArchiveError::Invalid(_))), "{odd:?}");
    }
    let (_source, mut nobodys) = copy(false, false);
    nobodys.instance.has_antigravity = false;
    let nobodys = nobodys.validate().err();
    assert!(
        matches!(nobodys, Some(ArchiveError::Invalid(_))),
        "{nobodys:?}"
    );
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn an_account_with_antigravity_alone_goes_with_any_proxy_and_with_none() {
    use super::configuration;
    use super::front_node_tests::{archived_fronted, archived_plain, import};
    use super::proxy_archive_tests::archived_node;

    let proxies = [archived_plain(), archived_node(), archived_fronted()];
    for proxy in proxies.map(Some).into_iter().chain([None]) {
        let (source, mut copy) = copy(false, false);
        copy.instance.proxy_id = proxy.as_ref().map(|proxy| proxy.proxy.id);
        copy.proxy = proxy;
        copy.validate().unwrap();
        let there = import(&source, copy);
        let account = there.applied.instance.id;
        let again = configuration::collect(&there.store, &there.secrets, account).unwrap();
        assert_eq!(again.schema, 7);
        assert_eq!(
            again.instance.providers().collect::<Vec<_>>(),
            [Provider::Antigravity]
        );
        again.validate().unwrap();
    }
}

#[test]
fn whoever_imports_one_is_to_sign_in_to_antigravity_again() {
    for (has_claude, has_antigravity) in [(true, true), (false, true), (true, false)] {
        let (source, mut manifest) = copy(has_claude, false);
        manifest.instance.has_antigravity = has_antigravity;
        let data = tempfile::tempdir().unwrap();
        let instances = data.path().join("instances");
        cm_platform::create_private_dir(&instances).unwrap();
        let mut store = Store::open(&data.path().join("state.db")).unwrap();
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        let secrets = MemoryStore::new();
        let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
        let account = store.instance(applied.instance.id).unwrap().unwrap();
        assert_eq!(account.has_antigravity, has_antigravity);
        let left_behind = ProviderAccountRecord {
            instance: account.id,
            provider: Provider::Antigravity,
            version: None,
            sign_in: Some(r#"{"kind":"leftBehind"}"#.into()),
            problem: None,
            models: None,
            quota: None,
            chat_limit: None,
        };
        assert_eq!(
            store.provider_accounts(Provider::Antigravity).unwrap(),
            Vec::from_iter(has_antigravity.then_some(left_behind))
        );
    }
}
