#![allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

const TEST_OWNER: Owner = Owner {
    provider: GUID::from_u128(0xbdfd035b_4cc6_4e77_81f1_0da04a8c4d0b),
    sublayer: GUID::from_u128(0x881efb4d_39c9_40ab_87b8_ee35b566d83f),
    name: "Claude Manager browser rule unit test",
};

struct TestOwner(Owner);
impl TestOwner {
    fn new() -> Self {
        let owner = Owner {
            provider: GUID::from_u128(uuid::Uuid::new_v4().as_u128()),
            sublayer: GUID::from_u128(uuid::Uuid::new_v4().as_u128()),
            name: "Claude Manager isolated browser rebind test",
        };
        assert!(!same_guid(owner.provider, OWNER.provider));
        assert!(!same_guid(owner.sublayer, OWNER.sublayer));
        Self(owner)
    }
}
impl Drop for TestOwner {
    fn drop(&mut self) {
        if let Err(error) = super::super::remove_provider(self.0.provider, self.0.sublayer) {
            eprintln!("test browser policy cleanup failed: {error}");
            assert!(
                std::thread::panicking(),
                "test browser policy cleanup failed"
            );
        }
    }
}

fn with_filter(test: impl FnOnce(&mut FWPM_FILTER0, &AppId)) {
    let app = AppId::read(&std::env::current_exe().unwrap()).unwrap();
    let mut provider = TEST_OWNER.provider;
    let mut condition = app.condition();
    let mut filter = FWPM_FILTER0 {
        filterKey: key_bytes(app.bytes(), DENIED_LAYERS[0]),
        providerKey: &mut provider,
        subLayerKey: TEST_OWNER.sublayer,
        layerKey: layer_key(DENIED_LAYERS[0]),
        flags: FWPM_FILTER_FLAG_PERSISTENT,
        numFilterConditions: 1,
        filterCondition: &mut condition,
        action: FWPM_ACTION0 {
            r#type: FWP_ACTION_BLOCK,
            ..Default::default()
        },
        ..Default::default()
    };
    test(&mut filter, &app);
}

#[test]
fn disabled_nonpersistent_and_permit_rules_are_not_kept_as_exact_blocks() {
    with_filter(|filter, app| {
        assert!(
            inventory::owned_rule(filter, &TEST_OWNER, app)
                .unwrap()
                .unwrap()
                .exact
        );
        for flags in [0, FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_DISABLED] {
            filter.flags = flags;
            assert!(
                !inventory::owned_rule(filter, &TEST_OWNER, app)
                    .unwrap()
                    .unwrap()
                    .exact
            );
        }
        filter.flags = FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_INDEXED;
        assert!(
            inventory::owned_rule(filter, &TEST_OWNER, app)
                .unwrap()
                .unwrap()
                .exact
        );
        filter.action.r#type = FWP_ACTION_PERMIT;
        assert!(
            !inventory::owned_rule(filter, &TEST_OWNER, app)
                .unwrap()
                .unwrap()
                .exact
        );
    });
}

#[test]
fn ownership_layer_and_key_mismatches_cannot_be_scheduled_for_deletion() {
    with_filter(|filter, app| {
        filter.subLayerKey = OWNER.sublayer;
        assert!(inventory::owned_rule(filter, &TEST_OWNER, app).is_err());
    });
    with_filter(|filter, app| {
        let mut foreign = OWNER.provider;
        filter.providerKey = &mut foreign;
        assert!(inventory::owned_rule(filter, &TEST_OWNER, app).is_err());
        filter.subLayerKey = OWNER.sublayer;
        assert!(
            inventory::owned_rule(filter, &TEST_OWNER, app)
                .unwrap()
                .is_none()
        );
    });
    with_filter(|filter, app| {
        filter.layerKey = FWPM_LAYER_OUTBOUND_TRANSPORT_V4;
        assert!(inventory::owned_rule(filter, &TEST_OWNER, app).is_err());
    });
    with_filter(|filter, app| {
        filter.filterKey = GUID::from_u128(1);
        assert!(inventory::owned_rule(filter, &TEST_OWNER, app).is_err());
    });
    with_filter(|filter, app| {
        filter.numFilterConditions = 0;
        assert!(inventory::owned_rule(filter, &TEST_OWNER, app).is_err());
    });
}

/// A copy of curl fetching from a local listener, under a name the rules can target.
fn reaches_listener(program: &Path, port: u16) -> bool {
    let output = Command::new(program)
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--noproxy",
            "*",
            "--max-time",
            "4",
        ])
        .arg(format!("http://127.0.0.1:{port}/"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let valid_body = output.stdout == b"cm-wfp-direct-fixture";
    println!(
        "direct fixture {:?}: exit={:?}, body_match={valid_body}",
        program.file_name(),
        output.status.code()
    );
    if !output.status.success() {
        eprintln!(
            "direct fixture stderr: {}",
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(2048)
                .collect::<String>()
        );
    }
    output.status.success() && valid_body
}

fn answer_fixture(mut stream: TcpStream, received: &AtomicUsize) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
        let count = stream.read(&mut buffer)?;
        if count == 0 || request.len() + count > 8192 {
            return Err(io::Error::other(
                "incomplete or oversized direct fixture request",
            ));
        }
        request.extend_from_slice(&buffer[..count]);
    }
    received.fetch_add(1, Ordering::SeqCst);
    // Read the complete request before closing; unread TCP data can reset the response.
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Length: 21\r\nConnection: close\r\n\r\ncm-wfp-direct-fixture",
    )
}

/// Run elevated (BFE changes need administrator rights), with no browser open:
/// `cm_runtime_service-<hash>.exe --ignored --nocapture the_rules_block`.
#[test]
#[ignore = "changes the machine's firewall rules; see the comment above"]
fn the_rules_block_only_the_named_program_until_removed() {
    let owner = TestOwner::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(AtomicUsize::new(0));
    let receipts = Arc::clone(&received);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Err(error) = answer_fixture(stream, &receipts) {
                eprintln!("direct fixture listener failed: {error}");
            }
        }
    });
    let directory = tempfile::tempdir().unwrap();
    let blocked = directory.path().join("cm-wfp-blocked.exe");
    let other = directory.path().join("cm-wfp-other.exe");
    for copy in [&blocked, &other] {
        std::fs::copy(r"C:\Windows\System32\curl.exe", copy).unwrap();
    }
    assert!(
        reaches_listener(&blocked, port),
        "reachable before the rules"
    );
    assert_eq!(received.load(Ordering::SeqCst), 1);

    isolate_owned(&blocked, &owner.0).unwrap();
    isolate_owned(&blocked, &owner.0).expect("a second call finds the rules in place");
    assert!(!reaches_listener(&blocked, port), "the rules block it");
    assert_eq!(
        received.load(Ordering::SeqCst),
        1,
        "the blocked program sent no request"
    );
    assert!(
        reaches_listener(&other, port),
        "other programs are untouched"
    );
    assert_eq!(received.load(Ordering::SeqCst), 2);

    super::super::remove_provider(owner.0.provider, owner.0.sublayer).unwrap();
    assert!(reaches_listener(&blocked, port), "reachable after removal");
    assert_eq!(received.load(Ordering::SeqCst), 3);
}

fn observed_keys(engine: &Engine, owner: &Owner, app: &AppId) -> Vec<u128> {
    let transaction = inventory::Transaction::begin(engine).unwrap();
    let mut keys: Vec<_> = inventory::scan(engine, owner, app)
        .unwrap()
        .into_iter()
        .map(|rule| rule.key)
        .collect();
    transaction.commit().unwrap();
    keys.sort_unstable();
    keys
}

/// Run elevated with --ignored --test-threads=1; every policy owner is unique to this test.
#[test]
#[ignore = "changes only dedicated test WFP owners; requires an administrator"]
fn rebinding_removes_stale_rules_keeps_foreign_rules_and_rolls_back_on_failure() {
    let owner = TestOwner::new();
    let foreign = TestOwner::new();
    let directory = tempfile::tempdir().unwrap();
    let old = directory.path().join("old.exe");
    let current = directory.path().join("current.exe");
    let unrelated = directory.path().join("foreign.exe");
    for program in [&old, &current, &unrelated] {
        std::fs::copy(r"C:\Windows\System32\curl.exe", program).unwrap();
    }
    isolate_owned(&old, &owner.0).unwrap();
    isolate_owned(&unrelated, &foreign.0).unwrap();
    let engine = open(false).unwrap();
    let old_app = AppId::read(&old).unwrap();
    let current_app = AppId::read(&current).unwrap();
    let foreign_app = AppId::read(&unrelated).unwrap();
    let foreign_keys = observed_keys(&engine, &foreign.0, &foreign_app);
    let old_keys = observed_keys(&engine, &owner.0, &old_app);
    assert_eq!(old_keys.len(), 6);
    {
        let _aborted = inventory::Transaction::begin(&engine).unwrap();
        reconcile_current(&engine, &owner.0, &current_app).unwrap();
        verify(&engine, &owner.0, &current_app).unwrap();
    }
    assert_eq!(observed_keys(&engine, &owner.0, &old_app), old_keys);
    assert_eq!(
        observed_keys(&engine, &foreign.0, &foreign_app),
        foreign_keys
    );
    let collision = key_bytes(current_app.bytes(), DENIED_LAYERS[0]);
    {
        let transaction = inventory::Transaction::begin(&engine).unwrap();
        let name = files::wide(OsStr::new("foreign browser rebind test collision")).unwrap();
        add_filter(
            &engine,
            &foreign.0,
            layer_key(DENIED_LAYERS[0]),
            collision,
            &mut [current_app.condition()],
            false,
            &name,
        )
        .unwrap();
        transaction.commit().unwrap();
    }
    assert!(
        isolate_owned(&current, &owner.0).is_err(),
        "a foreign key collision must abort"
    );
    assert_eq!(observed_keys(&engine, &owner.0, &old_app), old_keys);
    assert_eq!(observed_keys(&engine, &foreign.0, &foreign_app).len(), 7);
    {
        let transaction = inventory::Transaction::begin(&engine).unwrap();
        // SAFETY: this key was just installed under the dedicated foreign test owner.
        check(unsafe { FwpmFilterDeleteByKey0(engine.0, &collision) }).unwrap();
        transaction.commit().unwrap();
    }
    {
        let transaction = inventory::Transaction::begin(&engine).unwrap();
        let name = files::wide(OsStr::new("dedicated browser rebind test")).unwrap();
        for layer in DENIED_LAYERS {
            add_filter(
                &engine,
                &owner.0,
                layer_key(layer),
                key_bytes(current_app.bytes(), layer),
                &mut [current_app.condition()],
                false,
                &name,
            )
            .unwrap();
        }
        transaction.commit().unwrap();
    }
    assert_eq!(observed_keys(&engine, &owner.0, &current_app).len(), 12);
    isolate_owned(&current, &owner.0).unwrap();
    let current_keys = observed_keys(&engine, &owner.0, &current_app);
    assert_eq!(current_keys.len(), 6);
    assert!(old_keys.iter().all(|key| !current_keys.contains(key)));
    isolate_owned(&current, &owner.0).unwrap();
    assert_eq!(observed_keys(&engine, &owner.0, &current_app), current_keys);
    assert_eq!(
        observed_keys(&engine, &foreign.0, &foreign_app),
        foreign_keys
    );
}
