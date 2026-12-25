//! What Codex asks rings on the phone's activity as what Claude asks does, with the answers each
//! kind of request has by the rules of `push/allow.rs`: a plain command both of them, a host to
//! reach and what goes into an open terminal only the refusal.

use pretty_assertions::assert_eq;

use super::codex_allow::{Lines, asks, in_its_folder};
use super::*;

#[tokio::test(start_paused = true)]
async fn what_codex_asks_rings_there_with_the_answers_it_may_have() {
    let connects: Lines<'_> = &[("codex_card_connects", "Codex 要连到 example.com（https）。")];
    let types: Lines<'_> = &[("codex_card_types", "Codex 要往开着的终端（bash）里打字。")];
    let typed = in_its_folder("write_stdin --session-id 7 'y'");
    // What each is, and whether 允許 is on its notification and on the lock screen.
    let cases: [(String, Lines<'_>, (bool, bool)); 4] = [
        (in_its_folder("pnpm test"), &[], (true, true)),
        (in_its_folder("bash check.sh"), &[], (true, true)),
        ("https://example.com".to_owned(), connects, (true, false)),
        (typed, types, (true, false)),
    ];
    for (detail, lines, may_allow) in cases {
        let mut api = given(&["codex", "quickApprove"], Alerting::TAKEN).await;
        api.replies("Reading the tests");
        api.idle(Duration::from_secs(2)).await;
        api.codex_waits_on(&asks(&detail, lines));
        api.idle(TOLD).await;
        assert_eq!((api.alerts(), api.rung()), (1, vec![QUIET]), "{detail}");
        let told = api.told().remove(0);
        let need = api.last_summary().y.expect("a need");
        assert_eq!(need.pv, Provider::Codex, "{detail}");
        assert!(told.actions.deny && need.act & LIVE_ACT_DENY != 0);
        let allows = (told.actions.allow, need.act & LIVE_ACT_ALLOW != 0);
        assert_eq!(allows, may_allow, "{detail}");
        api.idle(Duration::from_secs(61)).await;
        assert_eq!(api.rung(), [QUIET, ALOUD], "{detail}");
    }
}
