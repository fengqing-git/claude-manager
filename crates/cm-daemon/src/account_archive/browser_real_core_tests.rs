//! Real-core acceptance of the Windows account copy on one computer. Every "computer" here is an
//! independent private data folder, a database and a one-time Credential Manager namespace, so
//! this never proves a transfer between two physical computers.
//!
//! Preconditions:
//! - A built core whose `cm-browser-manifest.json` has `profile_crypto: 1` and `profile_rekey: 1`.
//! - The ordinary desktop user's interactive session: these tests open real browser windows, and
//!   an SSH network logon has no credential store.
//! - No App data is read or written. Accounts live in temporary folders, keys in the namespace
//!   `cm-browser-copy-test-<uuid>`, and the only "website" is a local fixture behind a local proxy.
//! - The tests call the core directly, so the service's network isolation is not part of them.
//! - `TEMP` must name a folder with a protected private ACL. The archive code refuses inherited
//!   write access for other groups, and a default `TEMP` may grant that.
//!
//! Run them one at a time beside a copy of the test program, in the desktop session:
//!
//! ```text
//! set TEMP=%LOCALAPPDATA%\Temp\<private folder>
//! set BROWSER_ACCOUNT_COPY_CORE=D:\path\to\browser
//! set BROWSER_ACCOUNT_COPY_CORE_SHA256=<SHA-256 of that folder's cm-browser-manifest.json>
//! cm_daemon-<hash>.exe --ignored --nocapture --test-threads=1 ^
//!     account_archive::browser_real_core_tests
//! ```
//!
//! Set `BROWSER_ACCOUNT_COPY_OWN_NEW_FILES=1` to make new files the user's, as the daemon does;
//! run elevated, that is what a PC whose administrators own what they create looks like.
//!
//! Afterwards `cmdkey /list | findstr cm-browser-copy-test` must print nothing.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::fs;
use std::io::ErrorKind;
use std::time::Duration;

use cm_platform::SecretStore;
use tokio_util::sync::CancellationToken;

use super::browser_snapshot;
use crate::browser::rekey;
use crate::browser::rekey::real_core::{RealCore, logged_diagnostics};
use crate::browser::rekey::real_core_site::Site;

#[path = "browser_real_core_fixture.rs"]
mod fixture;
use fixture::{
    Computer, assert_converted, copy_of, export, import, profile_digest, removable, seeded_source,
    snapshot_of,
};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a new real core and the interactive desktop; see the module docs"]
async fn real_core_copies_keep_logins_storage_and_fingerprint_with_independent_keys() {
    let core = RealCore::from_environment();
    let site = Site::start().await;
    let mut first = Computer::new();
    let (source, seeded) = seeded_source(&core, &site, &mut first).await;
    let source_profile = first.profile(source.id);
    let source_identity = first.store.browser_identity(source.id).unwrap();
    let before = profile_digest(&source_profile);
    let archives = tempfile::tempdir().unwrap();

    let first_archive = archives.path().join("first.cmaccount");
    export(&first, source.id, &first_archive).await;
    assert_eq!(
        profile_digest(&source_profile),
        before,
        "export changes only its private copy"
    );

    let mut second = Computer::new();
    let copied = import(&mut second, &first_archive).await;
    let copied_profile = second.profile(copied.id);
    let copied_identity = second.store.browser_identity(copied.id).unwrap();
    assert_ne!(copied.id, source.id, "a copy has its own account identity");
    assert_eq!(copied_identity.seed, source_identity.seed);
    assert_eq!(copied_identity.encryption_version, 1);
    let copied_key_id = copied_identity.encryption_key_id.unwrap();
    assert_converted(&copied_profile, site.nonce());

    let read_back = core
        .visit(
            second.account(&copied, &copied_profile),
            &site,
            &site.check_url(),
        )
        .await;
    assert_eq!(read_back, seeded, "login, storage and fingerprint survive");

    let mut wrong = second.account(&copied, &copied_profile);
    wrong.key = Some(cm_platform::BrowserEncryptionKey::from_bytes([7; 32]));
    core.refuses(wrong, &site, &site.check_url()).await;
    assert!(logged_diagnostics().contains("profile_key_mismatch"));
    let mut no_account_key = second.account(&copied, &copied_profile);
    no_account_key.identity.encryption_version = 0;
    no_account_key.identity.encryption_key_id = None;
    no_account_key.key = None;
    core.refuses(no_account_key, &site, &site.check_url()).await;
    assert!(logged_diagnostics().contains("account_key_required"));
    assert!(!logged_diagnostics().contains("unknown_profile_error"));

    let still_usable = core
        .visit(
            first.account(&source, &source_profile),
            &site,
            &site.check_url(),
        )
        .await;
    assert_eq!(still_usable, seeded, "the source account keeps working");

    let second_archive = archives.path().join("second.cmaccount");
    export(&second, copied.id, &second_archive).await;
    let mut third = Computer::new();
    let recopied = import(&mut third, &second_archive).await;
    let recopied_profile = third.profile(recopied.id);
    let recopied_identity = third.store.browser_identity(recopied.id).unwrap();
    assert_ne!(recopied.id, copied.id);
    assert_ne!(recopied.id, source.id);
    assert_ne!(recopied_identity.encryption_key_id.unwrap(), copied_key_id);
    assert_ne!(
        third
            .secrets
            .browser_key(recopied_identity.encryption_key_id.unwrap())
            .unwrap()
            .unwrap()
            .as_bytes(),
        second
            .secrets
            .browser_key(copied_key_id)
            .unwrap()
            .unwrap()
            .as_bytes(),
        "every computer and every copy has its own key"
    );
    assert_converted(&recopied_profile, site.nonce());
    let read_back = core
        .visit(
            third.account(&recopied, &recopied_profile),
            &site,
            &site.check_url(),
        )
        .await;
    assert_eq!(read_back, seeded, "a copy of a copy keeps the same data");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a new real core and the interactive desktop; see the module docs"]
async fn real_core_copies_a_file_as_deep_as_the_account_can_hold() {
    const WINDOWS_PATH_LIMIT: usize = 259;
    let core = RealCore::from_environment();
    let site = Site::start().await;
    let mut first = Computer::new();
    let (source, _) = seeded_source(&core, &site, &mut first).await;
    let profile = first.profile(source.id);
    let folder = profile.join("Default").join("cm-deep-path-test");
    fs::create_dir_all(&folder).unwrap();
    let used = folder.as_os_str().len() + 1;
    let name = "d".repeat(WINDOWS_PATH_LIMIT - used);
    fs::write(folder.join(&name), b"deep").unwrap();
    let archives = tempfile::tempdir().unwrap();
    let archive = archives.path().join("deep.cmaccount");
    export(&first, source.id, &archive).await;
    assert_eq!(
        first.unfinished_conversions(),
        0,
        "a finished export leaves no copy behind"
    );

    let mut second = Computer::new();
    let copy = import(&mut second, &archive).await;
    let copied = second
        .profile(copy.id)
        .join("Default")
        .join("cm-deep-path-test")
        .join(&name);
    assert_eq!(fs::read(copied).unwrap(), b"deep");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a new real core and the interactive desktop; see the module docs"]
async fn real_core_refuses_app_bound_values_instead_of_dropping_them() {
    let core = RealCore::from_environment();
    let site = Site::start().await;
    let mut computer = Computer::new();
    let (source, _) = seeded_source(&core, &site, &mut computer).await;
    let before = profile_digest(&computer.profile(source.id));
    let workspace = tempfile::tempdir().unwrap();
    let snapshot = snapshot_of(&computer, &source, workspace.path()).await;
    let changed = rusqlite::Connection::open(
        cm_platform::without_verbatim_prefix(snapshot.path())
            .join("Default")
            .join("Network")
            .join("Cookies"),
    )
    .unwrap()
    .execute(
        "UPDATE cookies SET encrypted_value = CAST(X'763230' || substr(encrypted_value, 4) AS BLOB)",
        [],
    )
    .unwrap();
    assert!(changed > 0);
    let error = rekey::rekey(
        copy_of(&computer, &source, snapshot.path()),
        &CancellationToken::new(),
    )
    .await
    .expect_err("v20 data must stop the copy");
    assert!(
        matches!(
            error.kind(),
            ErrorKind::Unsupported | ErrorKind::InvalidData
        ),
        "{error}"
    );
    assert!(!snapshot.path().join("CM Profile Key").exists());
    assert_eq!(profile_digest(&computer.profile(source.id)), before);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a new real core and the interactive desktop; see the module docs"]
async fn real_core_conversion_stopped_at_any_point_leaves_nothing_running() {
    let core = RealCore::from_environment();
    let site = Site::start().await;
    let mut computer = Computer::new();
    let (source, _) = seeded_source(&core, &site, &mut computer).await;
    let workspace = tempfile::tempdir().unwrap();

    let snapshot = snapshot_of(&computer, &source, workspace.path()).await;
    let path = snapshot.path().to_owned();
    let token = CancellationToken::new();
    token.cancel();
    let error = rekey::rekey(copy_of(&computer, &source, &path), &token)
        .await
        .expect_err("a cancelled conversion cannot finish");
    assert_eq!(error.kind(), ErrorKind::Interrupted);
    assert!(!path.join("CM Profile Key").exists());
    drop(snapshot);
    removable(&path).await;

    for delay in [0, 20, 100, 400] {
        let parent = workspace.path().join(format!("dropped-{delay}"));
        cm_platform::create_private_dir(&parent).unwrap();
        let target = parent.join(source.id.to_string());
        cm_platform::create_private_dir(&target).unwrap();
        let snapshot = browser_snapshot::copy(
            &computer.profile(source.id),
            &target.join("browser"),
            &CancellationToken::new(),
        )
        .unwrap();
        let path = snapshot.path().to_owned();
        let token = CancellationToken::new();
        let copy = copy_of(&computer, &source, &path);
        let _ =
            tokio::time::timeout(Duration::from_millis(delay), rekey::rekey(copy, &token)).await;
        drop(snapshot);
        removable(&path).await;
    }
}

/// Changes a profile copy so the core must refuse it.
type Spoil = fn(&std::path::Path);

/// A file the core treats as opaque data, in a folder it does not read before converting.
fn opaque(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let folder = root.join("Default").join("cm-test");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(name);
    fs::write(&file, b"opaque").unwrap();
    file
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a new real core and the interactive desktop; see the module docs"]
async fn real_core_refusals_of_an_unsafe_copy_name_the_rule_it_broke() {
    let core = RealCore::from_environment();
    let site = Site::start().await;
    let mut computer = Computer::new();
    let (source, _) = seeded_source(&core, &site, &mut computer).await;
    let workspace = tempfile::tempdir().unwrap();
    // Outside the folders a legacy profile's pre-check reads, which refuses with its own code.
    let unsafe_copies: [(&str, Spoil); 3] = [
        (
            "rule=foreign_write_ace sid_kind=well_known:everyone mask=0x100116 at=Default/cm-test",
            |root| {
                let file = opaque(root, "shared");
                let output = cm_platform::std_child_output(
                    std::process::Command::new(
                        cm_platform::command_prompt()
                            .unwrap()
                            .with_file_name("icacls.exe"),
                    )
                    .arg(file)
                    .args(["/grant", "*S-1-1-0:(W)"]),
                )
                .unwrap();
                assert!(output.status.success(), "{output:?}");
            },
        ),
        ("rule=hard_link links=2 at=Default/cm-test", |root| {
            let file = opaque(root, "first");
            fs::hard_link(&file, file.with_file_name("second")).unwrap();
        }),
        ("rule=long_path length=260 at=Default/cm-test", |root| {
            let file = opaque(root, "x");
            let used = file.as_os_str().len() - 1;
            fs::write(file.with_file_name("d".repeat(260 - used)), b"deep").unwrap();
        }),
    ];
    for (index, (expected, spoil)) in unsafe_copies.into_iter().enumerate() {
        let parent = workspace.path().join(index.to_string());
        cm_platform::create_private_dir(&parent).unwrap();
        let snapshot = snapshot_of(&computer, &source, &parent).await;
        let root = cm_platform::without_verbatim_prefix(snapshot.path());
        spoil(&root);
        let error = rekey::rekey(
            copy_of(&computer, &source, snapshot.path()),
            &CancellationToken::new(),
        )
        .await
        .expect_err("the core must refuse this copy");
        assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
        let logged = logged_diagnostics();
        let line = logged
            .lines()
            .rev()
            .find(|line| line.contains("rule="))
            .unwrap_or_default();
        assert!(line.contains(expected), "{expected} in {logged}");
        assert!(line.contains("core_user=same"), "{line}");
        assert!(!line.contains("S-1-5-21"), "{line}");
    }

    let snapshot = snapshot_of(&computer, &source, workspace.path()).await;
    rekey::rekey(
        copy_of(&computer, &source, snapshot.path()),
        &CancellationToken::new(),
    )
    .await
    .unwrap_or_else(|error| panic!("{error}\n{}", logged_diagnostics()));
}
