use super::*;
use serde_json::json;

#[test]
fn interactive_keychain_warmup_requires_explicit_opt_in_and_a_bounded_mac_limit() {
    let input = json!({"v":1,"core":"unused-core","launcher":null,"runtime":"unused-runtime",
        "output":"unused-output","core_manifest_sha256":"","runtime_manifest_sha256":""});
    let defaults: Config = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(defaults.interactive_keychain_warmup_seconds, 0);
    assert_eq!(keychain_warmup_limit(0, false).unwrap(), None);
    assert_eq!(keychain_warmup_limit(0, true).unwrap(), None);
    assert_eq!(
        keychain_warmup_limit(180, true).unwrap(),
        Some(Duration::from_secs(180))
    );
    assert!(keychain_warmup_limit(181, true).is_err());
    assert!(keychain_warmup_limit(1, false).is_err());
    for value in [json!(-1), json!(1.5), json!(65536), json!("180")] {
        let mut input = input.clone();
        input["interactive_keychain_warmup_seconds"] = value;
        assert!(serde_json::from_value::<Config>(input).is_err());
    }
}
