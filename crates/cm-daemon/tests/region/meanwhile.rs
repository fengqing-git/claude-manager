//! A look that is on its way while its proxy is set another way: it has begun to read the old
//! settings.

use cm_client::Client;
use cm_daemon::Timing;
use cm_instance::testing::MockSocks;
use cm_model::InstanceId;
use tempfile::TempDir;

use crate::common::secrets::{Faults, HeldRead};
use crate::common::{TestDaemon, fast_timing};
use crate::exits::{BERLIN, CHICAGO, TOKYO, asks, claude_sees, exits_at, others_see};
use crate::running::move_proxy;
use crate::support::{launch_with_secrets, proxy, restless, running_follower, until_saved, view};

struct Meanwhile {
    daemon: TestDaemon,
    client: Client,
    faults: Faults,
    account: InstanceId,
    /// What the look waits in.
    read: HeldRead,
}

/// An account that runs behind `here`, until its proxy leads through `there`.
async fn moved_during_a_look(here: &MockSocks, there: &MockSocks) -> Meanwhile {
    let faults = Faults::default();
    let given = faults.clone();
    let dir = TempDir::new().unwrap();
    let timing = Timing {
        region: restless(),
        ..fast_timing()
    };
    let daemon = launch_with_secrets(dir, timing, |inner| given.wrap(inner), |_| {}).await;
    let client = daemon.client().await;
    let proxy = proxy(&client, "Travelling", here.address()).await;
    let account = running_follower(&client, "Work", proxy).await.id;
    // The account is up, so only the looks that go on read from here on.
    let read = faults.hold_node_read().await;
    move_proxy(&client, proxy, there.address().port()).await;
    Meanwhile {
        daemon,
        client,
        faults,
        account,
        read,
    }
}

#[tokio::test]
async fn claudes_site_is_asked_once_when_a_look_meets_a_change_of_the_proxy() {
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    claude_sees(&there, &CHICAGO);
    others_see(&there, &TOKYO);
    let meanwhile = moved_during_a_look(&here, &there).await;

    drop(meanwhile.read);
    until_saved(&meanwhile.daemon, meanwhile.account, CHICAGO.environment()).await;
    assert_eq!((asks(&here), asks(&there)), (1, 1));
    meanwhile.daemon.stop().await;
}

/// The look is told Berlin, and the one after it Chicago.
#[tokio::test]
async fn what_such_a_look_is_told_counts_for_nobody() {
    let (here, there) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&here, &TOKYO);
    exits_at(&there, &BERLIN);
    let mut meanwhile = moved_during_a_look(&here, &there).await;

    // It reads anew what changed and then asks. The first read after that is the next look's.
    while asks(&there) == 0 {
        let next = meanwhile.faults.hold_node_read();
        drop(meanwhile.read);
        meanwhile.read = next.await;
    }
    assert_eq!((asks(&here), asks(&there)), (1, 1));
    let account = view(&meanwhile.client, meanwhile.account).await.instance;
    assert_eq!(account.environment, TOKYO.environment());
    assert!(!account.is_timezone_settled);

    exits_at(&there, &CHICAGO);
    drop(meanwhile.read);
    until_saved(&meanwhile.daemon, meanwhile.account, CHICAGO.environment()).await;
    assert_eq!((asks(&here), asks(&there)), (1, 2));
    meanwhile.daemon.stop().await;
}
