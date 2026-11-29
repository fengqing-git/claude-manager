use super::*;

fn launch(fixture: &Fixture) -> Launch {
    let instance = fixture.instances[0].clone();
    Launch {
        local: None,
        profile: fixture
            .browsers
            .paths
            .instance_dir(instance.id)
            .join("browser"),
        identity: fixture.store.browser_identity(instance.id).unwrap(),
        encryption_key: None,
        instance,
        network: Arc::clone(&fixture.network),
        url: "about:blank".parse().unwrap(),
        location: None,
        ui_language: None,
    }
}

#[tokio::test]
async fn configurations_keep_the_account_version_and_reject_unknown_versions() {
    let fixture = Fixture::new();
    let mut launch = launch(&fixture);
    assert_eq!(launch.identity.algorithm_version, 2);
    for version in [1, 2] {
        launch.identity.algorithm_version = version;
        let value: serde_json::Value =
            serde_json::from_slice(&launch.configuration().unwrap()).unwrap();
        assert_eq!(value["algorithm"], version);
    }
    for version in [0, 3, u32::MAX] {
        launch.identity.algorithm_version = version;
        assert!(matches!(
            launch.configuration(),
            Err(BrowserUnavailableReason::IdentityCorrupt)
        ));
    }
}

#[tokio::test]
async fn legacy_core_accepts_only_legacy_accounts_without_falling_back() {
    let fixture = Fixture::new();
    let mut launch = launch(&fixture);
    assert!(matches!(
        launch.validate_fingerprint(1),
        Err(BrowserUnavailableReason::CoreInvalid)
    ));
    assert!(launch.validate_fingerprint(2).is_ok());
    launch.identity.algorithm_version = 1;
    assert!(launch.validate_fingerprint(1).is_ok());
    assert!(launch.validate_fingerprint(2).is_ok());
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
#[tokio::test]
async fn profile_copy_configuration_keeps_the_original_algorithm() {
    let fixture = Fixture::new();
    let launch = launch(&fixture);
    let mut copy = rekey::ProfileCopy {
        instance: launch.instance,
        target: InstanceId::generate(),
        profile: launch.profile,
        identity: launch.identity,
        source_key: None,
        target_key: cm_platform::BrowserEncryptionKey::from_bytes([37; 32]),
    };
    for version in [1, 2] {
        copy.identity.algorithm_version = version;
        let value: serde_json::Value =
            serde_json::from_slice(&copy.configuration("fixture-nonce").unwrap()).unwrap();
        assert_eq!(value["algorithm"], version);
    }
    for version in [0, 3, u32::MAX] {
        copy.identity.algorithm_version = version;
        assert!(copy.configuration("fixture-nonce").is_err());
    }
}
