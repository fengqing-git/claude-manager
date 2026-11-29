use cm_netstack::NetConfig;
use smoltcp::socket::tcp;

use crate::harness::*;

#[tokio::test]
async fn native_connections_share_the_guests_account_limit() {
    let mut vm = vm_with(|config: &mut NetConfig| config.limits.max_flows = 1).await;
    let destination = public(91, 443);
    let guest = vm.guest.open(destination).await;
    assert_eq!(vm.guest.state(guest), tcp::State::Established);
    let native = vm.stack.native();
    assert!(matches!(
        native.connect(public(92, 443)).await,
        Err(cm_netstack::NativeError::Limit)
    ));
    assert_eq!(vm.socks.connects_to(public(92, 443)), 0);
    native.close().await;
    assert_eq!(vm.guest.state(guest), tcp::State::Established);
    vm.guest
        .write_all(guest, b"still the guest's connection")
        .await;
    assert_eq!(
        vm.guest.read_exact(guest, 28).await,
        b"still the guest's connection"
    );
    vm.stack.shutdown().await;
}
