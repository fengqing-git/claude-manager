//! Once a phone had its day's notifications no more come, and what needs the person rings on its
//! Live Activity alone, which does not count into them.

use cm_remote::{DeviceId, Platform};
use pretty_assertions::assert_eq;

use super::crew::{PUSH, told_of};
use super::whole::asks_for;
use super::*;
use crate::crew::tests::fixture;
use crate::remote::push::pace::PER_PHONE_DAY;
use crate::remote::relay::frame::server;
use crate::remote::testing::phone::FakePhone;

impl Api {
    fn notified_on(&self, device: DeviceId) -> usize {
        let device = device.to_string();
        let pushes = self.harness.server.pushes();
        pushes.iter().filter(|push| push.device == device).count()
    }

    fn notified(&self) -> usize {
        self.notified_on(self.phone.device)
    }

    /// Cards come and are answered until the phone had its day's notifications.
    async fn has_its_day(&mut self, device: DeviceId) {
        for nth in 0..PER_PHONE_DAY {
            if self.notified_on(device) == PER_PHONE_DAY {
                break;
            }
            self.asks(&format!("earlier-{nth}"), "pnpm install");
            self.passes(8).await;
            self.replies("Installing");
            self.passes(32).await;
        }
        assert_eq!(self.notified_on(device), PER_PHONE_DAY);
    }
}

#[tokio::test(start_paused = true)]
async fn the_activity_rings_alone_with_all_it_says_and_offers() {
    let mut api = quick(Alerting::TAKEN).await;
    api.has_its_day(api.phone.device).await;
    let before = api.alerts();
    api.asks("request-1", "pnpm test");
    api.passes(6).await;
    assert_eq!((api.alerts(), api.notified()), (before + 1, PER_PHONE_DAY));
    let need = api.last_summary().y.expect("a need");
    assert_eq!(need.q.as_deref(), Some("pnpm test"));
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    assert_eq!(need.ans.expect("it is answered there").k, "request-1");

    // The next one is another matter; the same once more waits its thirty seconds.
    api.replies("Running the tests");
    api.asks("request-2", "pnpm lint");
    api.passes(6).await;
    assert_eq!(api.alerts(), before + 2);
    api.replies("Running the linter");
    api.asks("request-2", "pnpm lint");
    api.passes(20).await;
    assert_eq!(api.alerts(), before + 2);
    api.passes(20).await;
    assert_eq!(api.alerts(), before + 3);
    api.idle(LONG).await;
    assert_eq!((api.alerts(), api.notified()), (before + 3, PER_PHONE_DAY));

    // Whether the server alerted it or not.
    for alerting in [Alerting::NOT_TAKEN, Alerting::Unknown] {
        api.harness.server.set_alerting(alerting);
        api.replies("Running the linter");
        api.passes(40).await;
        api.asks("request-3", "pnpm build");
        api.idle(LONG).await;
        assert_eq!(api.notified(), PER_PHONE_DAY, "{alerting:?}");
    }

    // The day is over for the first ones, and notifications come again.
    api.harness.server.set_alerting(Alerting::TAKEN);
    api.replies("Building");
    api.idle(Duration::from_secs(24 * 60 * 60)).await;
    api.asks("request-4", "pnpm test");
    api.idle(LONG).await;
    assert_eq!(api.rung()[PER_PHONE_DAY..], [QUIET, ALOUD]);
}

/// 協作's as well; what is no need of the person's comes in no way.
#[tokio::test(start_paused = true)]
async fn a_members_question_rings_there_too() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    api.has_its_day(api.phone.device).await;
    let before = api.alerts();
    let task = fixture.start("Front").await;
    let question = asks_for(&fixture, &task, PUSH).await;
    api.idle(LONG).await;
    assert_eq!((api.alerts(), api.notified()), (before + 1, PER_PHONE_DAY));
    let need = api.last_summary().y.expect("a need");
    assert_eq!(need.q.as_deref(), Some(PUSH));
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    api.decides(&task, &question, true).await;
    api.passes(40).await;
    assert!(api.last_summary().y.is_none());
    assert_eq!((api.alerts(), api.notified()), (before + 1, PER_PHONE_DAY));
}

/// An older phone, and an Android phone, have no activity that rings: nothing comes, as ever.
#[tokio::test(start_paused = true)]
async fn nothing_rings_where_there_is_no_activity_that_does() {
    let mut older = given(&["crew2"], Alerting::TAKEN).await;
    older.has_its_day(older.phone.device).await;
    older.asks_to_run("pnpm test");
    older.idle(LONG).await;
    assert_eq!((older.alerts(), older.notified()), (0, PER_PHONE_DAY));

    let mut api = given(&["crew2"], Alerting::TAKEN).await;
    let mut phone = FakePhone::new(3);
    phone.platform = Platform::Android;
    let id = api.harness.pair(&mut api.conn, &mut phone).await;
    // Its pairing lasts once it opened a session.
    api.harness.connect(&mut api.conn, &mut phone).await;
    let gone = server::presence(&[(phone.device, false)]);
    api.conn.send(gone).await;
    api.notes.set_features(id, vec!["quickApprove".to_owned()]);
    api.has_its_day(phone.device).await;
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    let notified = api.notified_on(phone.device);
    assert_eq!((api.alerts(), notified), (0, PER_PHONE_DAY));
}
