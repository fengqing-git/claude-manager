//! What an account's agy has: its sign-in, its key and its conversations are in Linux and go where
//! that goes; what is kept of the conversations is on this computer and stays.

use cm_daemon::testing::{agy_copies, put_agy_copy};
use cm_store::Store;
use jiff::Timestamp;

use super::support::{DATA, FIRST, World, assert_moved};

const TALK: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";

#[tokio::test]
async fn what_is_kept_here_of_its_conversations_stays_where_it_is() {
    let mut world = World::new(DATA).await;
    let data = world.paths.data_dir().to_owned();
    // Had once, so that nothing looks for agy in this made-up Linux.
    let mut store = Store::open(&world.paths.state_db()).unwrap();
    let mut has_agy = |has| {
        store
            .set_has_antigravity(world.id, has, Timestamp::now())
            .unwrap()
    };
    has_agy(true);
    put_agy_copy(&data, world.id, TALK).await.unwrap();
    has_agy(false);
    drop(store);
    let kept = agy_copies(&data, world.id).await.unwrap();
    assert_eq!(kept, (vec![TALK.to_owned()], 1));
    for place in [FIRST, DATA] {
        assert_moved(&world.moves(place).await);
        world.settles().await;
        let kept = agy_copies(&data, world.id).await.unwrap();
        assert_eq!(kept, (vec![TALK.to_owned()], 1));
        world.starts().await;
    }
    world.delete().await.unwrap();
    assert_eq!(agy_copies(&data, world.id).await.unwrap(), (Vec::new(), 0));
}
