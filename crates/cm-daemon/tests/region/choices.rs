//! A time zone or language somebody chose is never changed, and its proxy is not even asked.
//! That something does not happen shows by another account, which follows and has moved on.

use cm_instance::testing::MockSocks;
use cm_proto::{ErrorCode, InstancePatch, InstanceState, NewInstance, UpdateInstance, method};

use crate::common::eventually;
use crate::exits::{BERLIN, TOKYO, checks, environment, exits_at};
use crate::support::{
    begin, choose_timezone, follower, held_back, launch, new_account, patient, proxy, rename,
    restless, running_follower, say_follows, start, stop, until_running, until_saved, update, view,
};
use crate::switch::{Line, Switch};

#[tokio::test]
async fn the_proxy_of_an_account_with_a_chosen_time_zone_is_never_asked() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let (chosen, followed) = (MockSocks::start().await, MockSocks::start().await);
    exits_at(&chosen, &TOKYO);
    exits_at(&followed, &TOKYO);
    let left_alone = proxy(&client, "Left alone", chosen.address()).await;
    let asked = proxy(&client, "Asked", followed.address()).await;
    let account = client
        .call::<method::InstanceCreate>(NewInstance {
            timezone: Some("Asia/Taipei".into()),
            ..new_account("Work", Some(left_alone))
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(account.follow_proxy_region, Some(false));
    assert!(account.is_timezone_settled);
    start(&client, account.id).await.unwrap();
    running_follower(&client, "Home", asked).await;

    let before = checks(&followed);
    eventually(|| async { checks(&followed) >= before + 3 }).await;
    assert_eq!(checks(&chosen), 0);
    let now = view(&client, account.id).await.instance;
    assert_eq!(now.environment, account.environment);
    daemon.stop().await;
}

#[tokio::test]
async fn what_somebody_sets_ends_the_following() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let proxy = proxy(&client, "Travelling", socks.address()).await;
    let zone = running_follower(&client, "Zone", proxy).await.id;
    let language = running_follower(&client, "Language", proxy).await.id;
    let stay = running_follower(&client, "Stay", proxy).await.id;
    let follower = running_follower(&client, "Follower", proxy).await.id;

    let zone = choose_timezone(&client, zone, "Asia/Taipei").await;
    assert_eq!(zone.environment, environment("Asia/Taipei", "ja_JP.UTF-8"));
    let patch = InstancePatch {
        locale: Some("zh_TW.UTF-8".into()),
        ..InstancePatch::default()
    };
    let language = update(&client, language, patch).await;
    assert_eq!(
        language.environment,
        environment("Asia/Tokyo", "zh_TW.UTF-8")
    );
    let stay = say_follows(&client, stay, false).await;
    assert_eq!(stay.environment, TOKYO.environment());

    exits_at(&socks, &BERLIN);
    until_saved(&daemon, follower, BERLIN.environment()).await;
    // Once more around, in case the others only came later.
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 2 }).await;
    for chosen in [zone, language, stay] {
        assert_eq!(chosen.follow_proxy_region, Some(false));
        assert!(chosen.is_timezone_settled);
        let now = view(&client, chosen.id).await.instance;
        assert_eq!(now.environment, chosen.environment, "{}", chosen.name);
    }
    daemon.stop().await;
}

#[tokio::test]
async fn an_answer_on_its_way_comes_too_late_for_what_somebody_chose_meanwhile() {
    let daemon = launch(restless()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let chosen = follower(&client, "Work", proxy).await.id;
    let other = follower(&client, "Home", proxy).await.id;
    begin(&client, other).await;
    eventually(|| async { line.met() > 0 }).await;
    let account = choose_timezone(&client, chosen, "Asia/Taipei").await;
    let wanted = environment("Asia/Taipei", "en_US.UTF-8");
    assert_eq!(account.environment, wanted);

    line.set(Line::Up);
    let account = until_running(&client, other).await;
    assert_eq!(account.environment, TOKYO.environment());
    let before = checks(&socks);
    eventually(|| async { checks(&socks) >= before + 2 }).await;
    let account = view(&client, chosen).await.instance;
    assert_eq!(account.environment, wanted);
    assert_eq!(account.follow_proxy_region, Some(false));
    daemon.stop().await;
}

/// Like any start under way; the account is to be stopped first, as it was before.
#[tokio::test]
async fn a_start_that_waits_takes_no_time_zone_until_it_is_stopped() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    begin(&client, id).await;
    eventually(|| async { line.met() > 0 }).await;
    for patch in [
        InstancePatch {
            timezone: Some("Asia/Taipei".into()),
            ..InstancePatch::default()
        },
        InstancePatch {
            locale: Some("zh_TW.UTF-8".into()),
            ..InstancePatch::default()
        },
    ] {
        let refused = client
            .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Busy);
    }
    let waiting = view(&client, id).await;
    assert_eq!(waiting.status.state, held_back());
    assert_eq!(waiting.instance.follow_proxy_region, Some(true));

    assert_eq!(stop(&client, id).await.state, InstanceState::Stopped);
    let chosen = choose_timezone(&client, id, "Asia/Taipei").await;
    assert_eq!(chosen.follow_proxy_region, Some(false));
    let met = line.met();
    start(&client, id).await.unwrap();
    assert_eq!(line.met(), met, "its proxy is not asked any more");
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment, chosen.environment);
    daemon.stop().await;
}

/// It would start on one that nobody chose and no proxy confirmed.
#[tokio::test]
async fn an_account_stops_following_only_with_a_time_zone_of_its_own() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    let stops = InstancePatch {
        follow_proxy_region: Some(false),
        ..InstancePatch::default()
    };
    let language = InstancePatch {
        locale: Some("zh_TW.UTF-8".into()),
        ..InstancePatch::default()
    };
    for patch in [stops.clone(), language] {
        let refused = client
            .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
    }
    assert_eq!(
        view(&client, id).await.instance.follow_proxy_region,
        Some(true)
    );

    line.set(Line::Up);
    start(&client, id).await.unwrap();
    let account = update(&client, id, stops).await;
    assert_eq!(account.follow_proxy_region, Some(false));
    assert_eq!(account.environment, TOKYO.environment());
    daemon.stop().await;
}

#[tokio::test]
async fn a_rename_says_nothing_about_the_time_zone() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &TOKYO);
    let line = Switch::before(&socks, Line::Silent).await;
    let proxy = proxy(&client, "Tokyo", line.address()).await;
    let follows = follower(&client, "Work", proxy).await.id;
    let chosen = follower(&client, "Home", proxy).await.id;
    choose_timezone(&client, chosen, "Asia/Taipei").await;

    let renamed = rename(&client, follows, "Office").await;
    assert_eq!(renamed.follow_proxy_region, Some(true));
    assert!(!renamed.is_timezone_settled, "nothing confirmed it yet");
    let renamed = rename(&client, chosen, "House").await;
    assert_eq!(renamed.follow_proxy_region, Some(false));
    assert!(renamed.is_timezone_settled);

    line.set(Line::Up);
    start(&client, follows).await.unwrap();
    let renamed = rename(&client, follows, "Work").await;
    assert_eq!(renamed.follow_proxy_region, Some(true));
    assert!(renamed.is_timezone_settled);
    assert_eq!(renamed.environment, TOKYO.environment());
    daemon.stop().await;
}

#[tokio::test]
async fn following_again_takes_the_exits_time_zone_at_once() {
    let daemon = launch(patient()).await;
    let client = daemon.client().await;
    let socks = MockSocks::start().await;
    exits_at(&socks, &BERLIN);
    let proxy = proxy(&client, "Berlin", socks.address()).await;
    let id = follower(&client, "Work", proxy).await.id;
    choose_timezone(&client, id, "Asia/Taipei").await;
    start(&client, id).await.unwrap();
    let account = view(&client, id).await.instance;
    assert_eq!(account.environment.timezone.as_str(), "Asia/Taipei");

    let account = say_follows(&client, id, true).await;
    assert_eq!(account.follow_proxy_region, Some(true));
    drop(client);
    until_saved(&daemon, id, BERLIN.environment()).await;
    daemon.stop().await;
}
