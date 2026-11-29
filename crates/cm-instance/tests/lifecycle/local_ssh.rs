//! The keys SSH clients on this computer may sign in with.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_instance::{InstanceError, InstanceState, LocalSshKeysError, MAX_LOCAL_SSH_KEYS, StopMode};

use crate::fixture::Fixture;

fn key_data(fill: u8) -> String {
    let mut blob = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
    blob.extend_from_slice(&[fill; 32]);
    STANDARD.encode(blob)
}

fn key(fill: u8) -> String {
    format!("ssh-ed25519 {} someone@laptop", key_data(fill))
}

#[tokio::test]
async fn local_ssh_keys_reach_linux_as_the_user_and_only_while_it_runs() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.created().await;

    // A stopped account stays stopped.
    assert!(matches!(
        fixture.runtime.set_local_ssh_keys(&[key(1)]).await,
        Err(InstanceError::NotRunning)
    ));
    assert!(matches!(fixture.state(), InstanceState::Stopped(_)));
    assert!(fixture.hypervisor.os.lock().unwrap().commands.is_empty());

    fixture.runtime.ensure_ready().await.unwrap();
    fixture
        .runtime
        .set_local_ssh_keys(&[key(1), key(2), key(1)])
        .await
        .unwrap();
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        assert_eq!(os.local_ssh_keys, Some(vec![key_data(1), key_data(2)]));
        // The fake guest fails the helper if it arrives under sudo.
        // Linux's own background work may run meanwhile; the helper's command is the one.
        let command = os
            .commands
            .iter()
            .rev()
            .find(|command| command.contains("cm-local-access"))
            .unwrap();
        assert!(command.starts_with("sh -c "), "{command}");
        assert_eq!(os.count("cm-local-access"), 1);
    }
    assert_eq!(fixture.runtime.activity().borrow().holds, 0);

    fixture.runtime.set_local_ssh_keys(&[]).await.unwrap();
    assert_eq!(
        fixture.hypervisor.os.lock().unwrap().local_ssh_keys,
        Some(Vec::new())
    );

    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert!(matches!(
        fixture.runtime.set_local_ssh_keys(&[]).await,
        Err(InstanceError::NotRunning)
    ));
}

#[tokio::test]
async fn bad_local_ssh_keys_are_refused_before_linux_hears_of_them() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    fixture.runtime.set_local_ssh_keys(&[key(1)]).await.unwrap();
    let scripts = fixture.hypervisor.os.lock().unwrap().scripts.len();

    let too_many: Vec<String> = (0u8..).take(MAX_LOCAL_SSH_KEYS + 1).map(key).collect();
    for keys in [
        vec![key(2), format!("command=\"id\" {}", key(3))],
        vec![format!("{}\nssh-ed25519 {}", key(2), key_data(3))],
        vec![format!("ssh-rsa {}", key_data(2))],
        too_many,
    ] {
        assert!(
            matches!(
                fixture.runtime.set_local_ssh_keys(&keys).await,
                Err(InstanceError::LocalSshKeys(
                    LocalSshKeysError::InvalidKey { .. } | LocalSshKeysError::TooManyKeys { .. }
                ))
            ),
            "{keys:?}"
        );
    }
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.scripts.len(), scripts);
    assert_eq!(os.local_ssh_keys, Some(vec![key_data(1)]));
}
