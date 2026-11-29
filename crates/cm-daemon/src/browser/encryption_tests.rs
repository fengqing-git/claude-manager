use super::*;

#[tokio::test]
async fn account_key_is_required_and_legacy_mode_never_accepts_one() {
    let fixture = Fixture::new();
    let instance = fixture.instances[0].clone();
    let mut launch = runtime::Launch {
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
    };
    let legacy: serde_json::Value =
        serde_json::from_slice(&launch.configuration().unwrap()).unwrap();
    assert_eq!(legacy["encryption"], serde_json::json!({"version": 0}));
    let old: serde_json::Value = serde_json::from_slice(
        &launch
            .configuration_with_crypto(None, false, false)
            .unwrap(),
    )
    .unwrap();
    assert!(old.get("encryption").is_none());
    assert_eq!(old.as_object().unwrap().len(), 13);
    launch.identity.encryption_version = cm_store::BROWSER_ENCRYPTION_VERSION;
    launch.identity.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    assert!(launch.configuration().is_err());
    assert!(
        launch
            .configuration_with_crypto(None, false, false)
            .is_err()
    );
    launch.encryption_key = Some(cm_platform::BrowserEncryptionKey::from_bytes([37; 32]));
    let encrypted: serde_json::Value =
        serde_json::from_slice(&launch.configuration().unwrap()).unwrap();
    assert_eq!(encrypted["encryption"]["version"], 1);
    assert_eq!(encrypted["encryption"]["key"], "25".repeat(32));
    launch.identity.encryption_version = 0;
    assert!(launch.configuration().is_err());
    launch.identity.encryption_version = 2;
    assert!(launch.configuration().is_err());
}

#[tokio::test]
async fn missing_account_key_prevents_launch_instead_of_falling_back() {
    let fixture = Fixture::new();
    let instance = fixture.instances[0].clone();
    let mut identity = fixture.store.browser_identity(instance.id).unwrap();
    identity.encryption_version = cm_store::BROWSER_ENCRYPTION_VERSION;
    identity.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    assert!(
        fixture
            .browsers
            .open(instance, identity, fixture.network.clone(), None, None)
            .await
            .is_err()
    );
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 0);
    assert!(!fixture.browsers.is_busy());
}

#[tokio::test]
async fn the_app_language_goes_only_to_cores_with_the_lan_notice() {
    let fixture = Fixture::new();
    let instance = fixture.instances[0].clone();
    let launch = runtime::Launch {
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
        ui_language: Some(cm_model::Language::ZhTw),
    };
    let read = |lan_access| -> serde_json::Value {
        serde_json::from_slice(
            &launch
                .configuration_with_crypto(None, false, lan_access)
                .unwrap(),
        )
        .unwrap()
    };
    let older = read(false);
    assert!(older.get("ui_language").is_none());
    assert_eq!(older.as_object().unwrap().len(), 13);
    let current = read(true);
    assert_eq!(current["ui_language"], "zh-TW");
    assert_eq!(current.as_object().unwrap().len(), 14);
    assert_ne!(current["language"], current["ui_language"]);
}
