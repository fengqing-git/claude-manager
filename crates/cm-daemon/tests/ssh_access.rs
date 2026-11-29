//! SSH access from this computer: what `ssh.list`, `ssh.enable`, `ssh.disable` and `ssh.test`
//! do to the settings in the home folder and to the keys in Linux. Accounts run on
//! cm-instance's fake hypervisor, the home folder is a temporary one, and this computer's
//! `ssh` is a stand-in that only ever parses the temporary settings (`common::ssh`). Nothing
//! here signs in to a real Linux: that needs a real VM and the `cm ssh-proxy` command, and has
//! no automated test yet.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use cm_proto::{ErrorCode, InstanceState, SshAccessState, method};
use common::real::until;
use common::ssh::{ALIAS, BLOCK, MANAGED_FOLDER, access, calls, disable, enable, target};
use common::ssh_fixture::{Fixture, mode, names};
use common::{TestDaemon, create_instance};

#[tokio::test]
async fn every_account_starts_without_ssh_access_and_nothing_is_written() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let first = create_instance(&client, "Work", None).await.instance;
    create_instance(&client, "Play", None).await;

    let listed = client.call::<method::SshList>(()).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].instance_id, first.id);
    assert_eq!(listed[0].alias, ALIAS);
    assert_eq!(listed[0].command, format!("ssh {ALIAS}"));
    assert_eq!(listed[1].alias, "claude2-dev");
    for access in &listed {
        assert!(!access.enabled);
        assert_eq!(access.state, SshAccessState::Disabled);
        assert_eq!(access.problem, None);
    }
    let tested = client
        .call::<method::SshTest>(target("Work"))
        .await
        .unwrap_err();
    assert_eq!(tested.code, ErrorCode::SshAccessDisabled);
    // Turning off what is off changes nothing and is no error.
    let off = disable(&client, "Work").await.unwrap();
    assert_eq!(off.state, SshAccessState::Disabled);
    let unknown = enable(&client, "nobody").await.unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);

    // Linux is made by the first start; until then there is nobody to sign in as.
    let early = enable(&client, "Work").await.unwrap_err();
    assert_eq!(early.code, ErrorCode::InstanceNotRunning);
    assert_eq!(early.param("account"), Some("claude1"));
    assert!(!daemon.home().join(".ssh").exists());
    assert!(calls(&common::ssh::program(daemon.dir.path())).is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn turning_access_on_writes_the_settings_and_lets_the_key_into_linux() {
    let fixture = Fixture::running().await;
    // Every start brings Linux in line, also for an account without SSH access.
    until(|| fixture.keys_in_linux() == Some(Vec::new())).await;

    let on = enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(on.instance_id, fixture.id);
    assert_eq!(
        (on.alias.as_str(), on.command.as_str()),
        (ALIAS, "ssh claude1-dev")
    );
    assert!(on.enabled);
    assert_eq!(on.state, SshAccessState::Ready);
    assert_eq!(on.problem, None);
    assert!(!on.user.is_empty());

    assert_eq!(fixture.user_config(), BLOCK);
    assert_eq!(names(&fixture.ssh_dir()), [MANAGED_FOLDER, "config"]);
    assert_eq!(mode(&fixture.ssh_dir().join(MANAGED_FOLDER)), 0o700);
    let config = std::fs::read_to_string(fixture.managed("config")).unwrap();
    let program = fixture.daemon.daemon.dir.path().join("app/cm");
    for line in [
        format!("\nHost {ALIAS}\n"),
        format!("\n  User {}\n", on.user),
        format!(
            "\n  ProxyCommand \"{}\" ssh-proxy {}\n",
            program.display(),
            fixture.id
        ),
        format!("\n  IdentityFile \"~/.ssh/{MANAGED_FOLDER}/keys/{ALIAS}\"\n"),
        "\n  IdentitiesOnly yes\n".to_owned(),
        "\n  ForwardAgent no\n".to_owned(),
    ] {
        assert!(
            config.contains(&line),
            "{line:?} is missing from:\n{config}"
        );
    }
    let host_key = std::fs::read_to_string(
        fixture
            .daemon
            .daemon
            .paths
            .instance_dir(fixture.id)
            .join("keys/host_ed25519.pub"),
    )
    .unwrap();
    let host_key: Vec<&str> = host_key.split(' ').take(2).collect();
    assert_eq!(
        std::fs::read_to_string(fixture.managed("known_hosts")).unwrap(),
        format!("{ALIAS} {}\n", host_key.join(" "))
    );
    let private = fixture.managed(&format!("keys/{ALIAS}"));
    assert_eq!(mode(&private), 0o600);
    assert!(
        std::fs::read_to_string(&private)
            .unwrap()
            .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\n")
    );
    assert_eq!(
        fixture.keys_in_linux(),
        Some(vec![fixture.public_key_data()])
    );
    // The check that ssh reads the section went through the stand-in, never the user's ssh.
    assert_eq!(calls(&fixture.ssh_program()), [format!("-G -- {ALIAS}")]);

    // Turning it on again repairs: the same key, a block the user removed is back.
    let key = fixture.public_key_data();
    std::fs::write(fixture.ssh_dir().join("config"), "Host work\n").unwrap();
    let broken = access(&fixture.client, ALIAS).await;
    assert_eq!(broken.state, SshAccessState::Error);
    assert_eq!(broken.problem.unwrap().code, ErrorCode::SshAccessDisabled);
    let again = enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(again.state, SshAccessState::Ready);
    assert_eq!(fixture.user_config(), format!("{BLOCK}Host work\n"));
    assert_eq!(fixture.public_key_data(), key);
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn turning_access_off_removes_the_settings_and_the_key() {
    let fixture = Fixture::running().await;
    std::fs::create_dir(fixture.ssh_dir()).unwrap();
    std::fs::write(fixture.ssh_dir().join("config"), "Host work\n  User me\n").unwrap();
    enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(
        fixture.user_config(),
        format!("{BLOCK}Host work\n  User me\n")
    );

    let off = disable(&fixture.client, "Work").await.unwrap();
    assert!(!off.enabled);
    assert_eq!(off.state, SshAccessState::Disabled);
    assert_eq!(fixture.user_config(), "Host work\n  User me\n");
    assert_eq!(names(&fixture.ssh_dir()), ["config"]);
    assert_eq!(fixture.keys_in_linux(), Some(Vec::new()));
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_stopped_account_gets_its_key_when_it_next_starts() {
    let fixture = Fixture::stopped().await;
    let on = enable(&fixture.client, "Work").await.unwrap();
    assert_eq!(on.state, SshAccessState::Stopped);
    let key = fixture.public_key_data();
    assert_ne!(fixture.keys_in_linux(), Some(vec![key.clone()]));
    let status = fixture
        .client
        .call::<method::InstanceGet>(target("Work"))
        .await
        .unwrap()
        .status;
    assert_eq!(
        status.state,
        InstanceState::Stopped,
        "enabling starts nothing"
    );

    fixture.start().await;
    until(|| fixture.keys_in_linux() == Some(vec![key.clone()])).await;
    assert_eq!(
        access(&fixture.client, ALIAS).await.state,
        SshAccessState::Ready
    );

    // Turned off while stopped: the key stays in Linux until its next start takes it out.
    fixture.stop().await;
    disable(&fixture.client, "Work").await.unwrap();
    assert_eq!(fixture.keys_in_linux(), Some(vec![key]));
    fixture.start().await;
    until(|| fixture.keys_in_linux() == Some(Vec::new())).await;
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_host_of_the_users_own_with_the_same_name_is_refused_and_nothing_is_written() {
    let fixture = Fixture::stopped().await;
    let theirs = format!("Host other {ALIAS}\n  HostName example.com\n");
    std::fs::create_dir(fixture.ssh_dir()).unwrap();
    std::fs::write(fixture.ssh_dir().join("config"), &theirs).unwrap();

    let refused = enable(&fixture.client, "Work").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::SshAliasConflict);
    assert_eq!(refused.param("alias"), Some(ALIAS));
    assert_eq!(fixture.user_config(), theirs);
    assert_eq!(names(&fixture.ssh_dir()), ["config"]);
    let listed = access(&fixture.client, ALIAS).await;
    assert!(!listed.enabled);
    assert!(calls(&fixture.ssh_program()).is_empty());
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn settings_that_cannot_be_changed_or_that_ssh_refuses_leave_everything_as_it_was() {
    let fixture = Fixture::stopped().await;
    std::fs::create_dir(fixture.ssh_dir()).unwrap();
    let config = fixture.ssh_dir().join("config");
    std::fs::write(&config, "Host work\n").unwrap();
    let other_name = fixture.daemon.daemon.home().join("other-name");
    std::fs::hard_link(&config, &other_name).unwrap();
    let refused = enable(&fixture.client, "Work").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::SshConfigNotWritable);
    assert_eq!(refused.param("file"), Some("~/.ssh/config"));
    assert_eq!(names(&fixture.ssh_dir()), ["config"]);
    std::fs::remove_file(&other_name).unwrap();

    // ssh itself says no: what was written is taken back.
    let rejects = PathBuf::from(format!("{}.rejects", fixture.ssh_program().display()));
    std::fs::write(&rejects, "terminating, 1 bad configuration options\n").unwrap();
    let refused = enable(&fixture.client, "Work").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::SshConfigNotWritable);
    assert_eq!(refused.param("file"), Some("~/.ssh/config"));
    assert!(refused.message.contains("bad configuration options"));
    assert_eq!(fixture.user_config(), "Host work\n");
    assert_eq!(names(&fixture.ssh_dir()), ["config"]);
    assert!(!access(&fixture.client, ALIAS).await.enabled);

    std::fs::remove_file(&rejects).unwrap();
    assert!(enable(&fixture.client, "Work").await.unwrap().enabled);
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn without_an_ssh_program_nothing_is_written() {
    let fixture = Fixture::stopped().await;
    std::fs::remove_file(fixture.ssh_program()).unwrap();
    let refused = enable(&fixture.client, "Work").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::SshClientMissing);
    assert!(!fixture.ssh_dir().exists());
    assert!(!access(&fixture.client, ALIAS).await.enabled);
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_test_signs_in_with_this_computers_ssh_and_never_starts_the_account() {
    let fixture = Fixture::stopped().await;
    enable(&fixture.client, "Work").await.unwrap();
    let stopped = fixture
        .client
        .call::<method::SshTest>(target("Work"))
        .await
        .unwrap_err();
    assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
    assert_eq!(stopped.param("account"), Some("claude1"));
    let status = fixture
        .client
        .call::<method::InstanceGet>(target("Work"))
        .await
        .unwrap()
        .status;
    assert_eq!(status.state, InstanceState::Stopped);

    fixture.start().await;
    let passed = fixture
        .client
        .call::<method::SshTest>(target("Work"))
        .await
        .unwrap();
    assert_eq!(passed.instance_id, fixture.id);
    assert!(passed.is_reachable);
    assert_eq!(passed.detail, None);
    assert_eq!(
        calls(&fixture.ssh_program()).last().unwrap(),
        &format!(
            "-T -o BatchMode=yes -o ConnectTimeout=10 -o ControlMaster=no -o ControlPath=none \
             -- {ALIAS} true"
        )
    );

    let fails = PathBuf::from(format!("{}.fails", fixture.ssh_program().display()));
    std::fs::write(
        &fails,
        "Warning: something\nwork@claude1-dev: Permission denied (publickey).\n",
    )
    .unwrap();
    let failed = fixture
        .client
        .call::<method::SshTest>(target("Work"))
        .await
        .unwrap();
    assert!(!failed.is_reachable);
    assert_eq!(
        failed.detail.as_deref(),
        Some("work@claude1-dev: Permission denied (publickey).")
    );
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn the_private_key_is_in_neither_answers_nor_the_database() {
    let fixture = Fixture::stopped().await;
    let on = enable(&fixture.client, "Work").await.unwrap();
    let private = std::fs::read_to_string(fixture.managed(&format!("keys/{ALIAS}"))).unwrap();
    let body: Vec<&str> = private
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    assert!(!body.is_empty());
    let answer = serde_json::to_string(&on).unwrap();
    let listed = fixture.client.call::<method::SshList>(()).await.unwrap();
    let listed = serde_json::to_string(&listed).unwrap();
    // The database and whatever SQLite keeps beside it.
    let database = fixture.daemon.daemon.paths.state_db();
    let beside = database.parent().unwrap();
    let stored: Vec<(String, String)> = names(beside)
        .into_iter()
        .filter_map(|name| {
            let bytes = std::fs::read(beside.join(&name)).ok()?;
            Some((name, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect();
    assert!(database.exists() && !stored.is_empty());
    for line in body {
        assert!(!answer.contains(line) && !listed.contains(line));
        for (name, text) in &stored {
            assert!(!text.contains(line), "{name} holds the private key");
        }
    }
    fixture.daemon.stop().await;
}
