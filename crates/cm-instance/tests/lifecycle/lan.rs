//! LAN access: the gateway starts with the account's setting, and a change applies at once
//! while Linux keeps running.

use crate::fixture::Fixture;

#[tokio::test]
async fn the_gateway_starts_with_the_accounts_lan_access() {
    let off = Fixture::new();
    assert!(!off.runtime.net().lan_access());
    let on = Fixture::with(|spec| spec.lan_access = true);
    assert!(on.runtime.net().lan_access());
}

#[tokio::test]
async fn lan_access_changes_while_linux_keeps_running() {
    let fixture = Fixture::new().ready().await;
    fixture.runtime.set_lan_access(true);
    assert!(fixture.runtime.net().lan_access());
    fixture.runtime.set_lan_access(false);
    assert!(!fixture.runtime.net().lan_access());
    assert!(fixture.state().is_ready());
    assert!(!fixture.hypervisor.last_vm().is_stopped());
    assert_eq!(fixture.hypervisor.launches(), 1);
}
