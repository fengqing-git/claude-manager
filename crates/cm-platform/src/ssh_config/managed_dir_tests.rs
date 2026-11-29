//! The folder Claude Manager owns: what it holds, for whom, and what never gets its keys.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};

use tempfile::TempDir;

use super::fixtures::{HOST_KEY_DATA, PRIVATE_KEY, PROGRAM, PUBLIC_KEY, host};
use super::test_home::{BLOCK, Home, mode, names};
use super::*;

#[test]
fn the_managed_folder_is_the_users_alone_and_holds_what_ssh_reads() {
    let home = Home::with_config(b"Host work\n");
    fs::set_permissions(home.path(".ssh"), Permissions::from_mode(0o755)).unwrap();
    let mut second = host("claude2", "/opt/my tools/cm");
    second.private_key = zeroize::Zeroizing::new("no line break at the end".to_owned());
    home.files
        .write_hosts(&[host("claude1", PROGRAM), second])
        .unwrap();

    let dir = home.files.managed_dir();
    assert_eq!(dir, home.path(".ssh/claude-manager.d"));
    assert_eq!(names(&dir), ["config", "keys", "known_hosts"]);
    assert_eq!(
        names(&dir.join("keys")),
        ["claude1", "claude1.pub", "claude2", "claude2.pub"]
    );
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("keys")), 0o700);
    for file in ["config", "known_hosts", "keys/claude1", "keys/claude1.pub"] {
        assert_eq!(mode(&dir.join(file)), 0o600, "{file}");
    }
    assert_eq!(
        mode(&home.path(".ssh")),
        0o755,
        "the user's folder is theirs"
    );

    let config = fs::read_to_string(dir.join("config")).unwrap();
    assert!(config.contains("\nHost claude1\n") && config.contains("\nHost claude2\n"));
    assert!(config.contains("\n  ProxyCommand \"/opt/my tools/cm\" ssh-proxy "));
    assert_eq!(
        fs::read_to_string(dir.join("known_hosts")).unwrap(),
        format!("claude1 ssh-ed25519 {HOST_KEY_DATA}\nclaude2 ssh-ed25519 {HOST_KEY_DATA}\n")
    );
    assert_eq!(
        fs::read_to_string(dir.join("keys/claude1")).unwrap(),
        PRIVATE_KEY
    );
    assert_eq!(
        fs::read_to_string(dir.join("keys/claude2")).unwrap(),
        "no line break at the end\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("keys/claude1.pub")).unwrap(),
        format!("{PUBLIC_KEY}\n")
    );
}

#[test]
fn rewriting_drops_the_keys_of_accounts_that_lost_access() {
    let home = Home::new();
    home.turn_on(&["claude1", "claude2"]);
    let dir = home.files.managed_dir();
    fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(dir.join("keys/claude2"), Permissions::from_mode(0o644)).unwrap();
    fs::write(
        dir.join("keys/.claude1.claude-manager-edit-1"),
        "left by a crash",
    )
    .unwrap();
    fs::create_dir(dir.join("keys/stray")).unwrap();
    fs::write(dir.join("keys/stray/file"), "x").unwrap();
    symlink(home.files.user_config(), dir.join("stray-link")).unwrap();
    let block = home.config();

    home.files
        .write_hosts(&[host("claude2", "/new/place/cm")])
        .unwrap();
    assert_eq!(
        names(&dir),
        ["config", "created-user-config", "keys", "known_hosts"]
    );
    assert_eq!(names(&dir.join("keys")), ["claude2", "claude2.pub"]);
    assert_eq!(
        mode(&dir),
        0o700,
        "loosened permissions are tightened again"
    );
    assert_eq!(mode(&dir.join("keys/claude2")), 0o600);
    let config = fs::read_to_string(dir.join("config")).unwrap();
    assert!(!config.contains("claude1"));
    assert!(config.contains("ProxyCommand \"/new/place/cm\" ssh-proxy "));
    assert_eq!(home.config(), block, "the user's file is not touched");

    home.files.write_hosts(&[]).unwrap();
    assert!(names(&dir.join("keys")).is_empty());
    assert_eq!(fs::read_to_string(dir.join("known_hosts")).unwrap(), "");
    home.files.remove().unwrap();
    assert!(names(&home.path(".ssh")).is_empty());
}

#[test]
fn a_link_in_place_of_the_managed_folder_gets_no_keys() {
    let elsewhere = TempDir::new().unwrap();
    let home = Home::with_config(BLOCK.as_bytes());
    symlink(elsewhere.path(), home.files.managed_dir()).unwrap();
    let error = home
        .files
        .write_hosts(&[host("claude1", PROGRAM)])
        .unwrap_err();
    assert!(
        matches!(error, SshConfigError::NotAFolder { .. }),
        "{error}"
    );
    assert_eq!(error.path(), Some(home.files.managed_dir().as_path()));
    assert!(names(elsewhere.path()).is_empty());

    fs::write(elsewhere.path().join("theirs"), "x").unwrap();
    home.files.remove().unwrap();
    assert_eq!(
        names(elsewhere.path()),
        ["theirs"],
        "what it leads to stays"
    );
    assert_eq!(home.config(), b"", "the block is gone all the same");
}

/// Such as a key the user keeps under the very name the folder would take.
#[test]
fn a_file_named_like_the_managed_folder_stays_as_it_is() {
    let home = Home::new();
    fs::create_dir(home.path(".ssh")).unwrap();
    fs::write(home.files.managed_dir(), "the user's own").unwrap();
    fs::set_permissions(home.files.managed_dir(), Permissions::from_mode(0o644)).unwrap();
    let untouched = |home: &Home| {
        assert_eq!(
            fs::read(home.files.managed_dir()).unwrap(),
            b"the user's own"
        );
        assert_eq!(mode(&home.files.managed_dir()), 0o644);
    };

    let error = home
        .files
        .write_hosts(&[host("claude1", PROGRAM)])
        .unwrap_err();
    assert!(
        matches!(error, SshConfigError::NotAFolder { .. }),
        "{error}"
    );
    untouched(&home);
    assert!(matches!(
        home.files.add_include(),
        Err(SshConfigError::NotAFolder { .. })
    ));
    assert_eq!(
        names(&home.path(".ssh")),
        ["claude-manager.d"],
        "no settings file is created when it could not be told apart later"
    );

    fs::write(home.files.user_config(), "Host work\n").unwrap();
    assert!(home.files.add_include().unwrap());
    home.files.remove().unwrap();
    assert_eq!(home.config(), b"Host work\n");
    untouched(&home);
}

#[test]
fn an_invalid_host_writes_nothing() {
    let home = Home::new();
    let hosts = [host("claude1", PROGRAM), host("claude2", "relative/cm")];
    assert!(matches!(
        home.files.write_hosts(&hosts),
        Err(SshConfigError::InvalidHost { alias, what: "program path" }) if alias == "claude2"
    ));
    assert!(!home.path(".ssh").exists());
}

#[test]
fn the_keys_go_even_when_the_users_file_cannot_be_changed() {
    let home = Home::with_config(b"Host work\n");
    home.turn_on(&["claude1"]);
    fs::hard_link(home.files.user_config(), home.path("other-name")).unwrap();
    assert!(matches!(
        home.files.remove(),
        Err(SshConfigError::HardLinked { .. })
    ));
    assert!(!home.files.managed_dir().exists());
    assert_eq!(home.config(), format!("{BLOCK}Host work\n").as_bytes());
}

/// The folder has a name of its own because people keep things called `claude-manager` here.
#[test]
fn a_file_named_claude_manager_is_not_in_the_way() {
    let home = Home::with_config(b"Host work\n");
    let theirs = home.path(".ssh/claude-manager");
    fs::write(&theirs, "the user's own").unwrap();
    home.turn_on(&["claude1"]);
    assert_eq!(
        names(&home.path(".ssh")),
        ["claude-manager", "claude-manager.d", "config"]
    );
    assert!(
        home.config()
            .starts_with(b"# >>> claude-manager >>>\nInclude claude-manager.d/config\n")
    );
    home.files.remove().unwrap();
    assert_eq!(names(&home.path(".ssh")), ["claude-manager", "config"]);
    assert_eq!(fs::read(&theirs).unwrap(), b"the user's own");
}

#[test]
fn reads_back_only_a_key_it_could_have_written() {
    let home = Home::new();
    assert!(home.files.stored_private_key("claude1").unwrap().is_none());
    home.turn_on(&["claude1", "claude2"]);
    let stored = home.files.stored_private_key("claude1").unwrap().unwrap();
    assert_eq!(stored.as_str(), PRIVATE_KEY);
    assert!(home.files.stored_private_key("claude3").unwrap().is_none());

    let keys = home.files.managed_dir().join("keys");
    let elsewhere = TempDir::new().unwrap();
    fs::write(elsewhere.path().join("key"), PRIVATE_KEY).unwrap();
    fs::remove_file(keys.join("claude1")).unwrap();
    symlink(elsewhere.path().join("key"), keys.join("claude1")).unwrap();
    assert!(home.files.stored_private_key("claude1").unwrap().is_none());
    fs::write(keys.join("claude2"), "k".repeat(16 * 1024 + 1)).unwrap();
    assert!(home.files.stored_private_key("claude2").unwrap().is_none());
    fs::write(keys.join("claude2"), [0xff, 0xfe]).unwrap();
    assert!(home.files.stored_private_key("claude2").unwrap().is_none());

    for alias in ["../config", "claude1/../claude2", "", "Claude1"] {
        assert!(
            matches!(
                home.files.stored_private_key(alias),
                Err(SshConfigError::InvalidHost { what: "alias", .. })
            ),
            "{alias:?}"
        );
    }
    home.files.remove().unwrap();
    symlink(elsewhere.path(), home.files.managed_dir()).unwrap();
    fs::create_dir(elsewhere.path().join("keys")).unwrap();
    fs::write(elsewhere.path().join("keys/claude1"), PRIVATE_KEY).unwrap();
    assert!(home.files.stored_private_key("claude1").unwrap().is_none());
}
