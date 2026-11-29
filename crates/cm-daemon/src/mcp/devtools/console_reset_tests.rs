use super::*;

fn enable(id: u64, session: &str) -> Value {
    json!({"id":id,"method":"Runtime.enable","sessionId":session})
}

#[test]
fn an_enable_waits_for_its_page_history_to_be_cleared_with_later_commands_behind_it() {
    let mut reset = ConsoleReset::default();
    let now = Instant::now();
    let sent = reset.outgoing(enable(3, "A"), now);
    assert_eq!(
        sent,
        vec![json!({"id":i32::MAX,"method":"Runtime.discardConsoleEntries","sessionId":"A"})]
    );
    let later = json!({"id":4,"method":"Page.enable","sessionId":"A"});
    assert!(reset.outgoing(later.clone(), now).is_empty());
    let other = json!({"id":5,"method":"Page.enable","sessionId":"B"});
    assert_eq!(reset.outgoing(other.clone(), now), vec![other]);
    let browser = json!({"id":6,"method":"Target.getTargets"});
    assert_eq!(reset.outgoing(browser.clone(), now), vec![browser]);

    assert!(
        reset
            .answer(&json!({"id":4,"sessionId":"A","result":{}}), now)
            .is_none()
    );
    assert!(
        reset
            .answer(&json!({"id":i32::MAX,"sessionId":"B","result":{}}), now)
            .is_none()
    );
    let released = reset
        .answer(&json!({"id":i32::MAX,"sessionId":"A","result":{}}), now)
        .unwrap();
    assert_eq!(released.messages, vec![enable(3, "A"), later]);
    assert_eq!(released.error, None);
    assert_eq!(reset.deadline(), None);
    let next = json!({"id":7,"method":"Page.reload","sessionId":"A"});
    assert_eq!(reset.outgoing(next.clone(), now), vec![next]);
}

#[test]
fn a_refused_clearing_still_lets_the_enable_through() {
    let mut reset = ConsoleReset::default();
    let now = Instant::now();
    reset.outgoing(enable(1, "A"), now);
    let released = reset
        .answer(&json!({"id":i32::MAX,"sessionId":"A","error":{"code":-32000,"message":"Session with given id not found."}}), now)
        .unwrap();
    assert_eq!(released.messages, vec![enable(1, "A")]);
    assert_eq!(
        released.error.as_deref(),
        Some("Session with given id not found.")
    );
}

#[test]
fn an_unanswered_clearing_releases_the_enable_after_the_wait() {
    let mut reset = ConsoleReset::default();
    let now = Instant::now();
    reset.outgoing(enable(1, "A"), now);
    reset.outgoing(enable(2, "B"), now + Duration::from_secs(1));
    assert_eq!(reset.deadline(), Some(now + WAIT));
    assert!(
        reset
            .expired(now + WAIT - Duration::from_millis(1))
            .is_empty()
    );
    assert_eq!(reset.expired(now + WAIT), vec![vec![enable(1, "A")]]);
    assert_eq!(reset.deadline(), Some(now + Duration::from_secs(1) + WAIT));
    reset.clear();
    assert_eq!(reset.deadline(), None);
    assert!(
        reset
            .answer(&json!({"id":i32::MAX - 1,"sessionId":"B","result":{}}), now)
            .is_none()
    );
}

#[test]
fn too_many_waiting_commands_go_at_once_in_order() {
    let mut reset = ConsoleReset::default();
    let now = Instant::now();
    reset.outgoing(enable(0, "A"), now);
    for id in 1..HELD_LIMIT as u64 {
        assert!(
            reset
                .outgoing(json!({"id":id,"method":"Page.enable","sessionId":"A"}), now)
                .is_empty()
        );
    }
    let released = reset.outgoing(
        json!({"id":HELD_LIMIT,"method":"Page.enable","sessionId":"A"}),
        now,
    );
    assert_eq!(released.len(), HELD_LIMIT + 1);
    assert_eq!(released[0], enable(0, "A"));
    assert_eq!(released[HELD_LIMIT]["id"], HELD_LIMIT);
    assert_eq!(reset.deadline(), None);
}

#[test]
fn an_enable_behind_another_waits_for_its_own_clearing() {
    let mut reset = ConsoleReset::default();
    let now = Instant::now();
    reset.outgoing(enable(1, "A"), now);
    let log = json!({"id":2,"method":"Log.enable","sessionId":"A"});
    let network = json!({"id":3,"method":"Network.enable","sessionId":"A"});
    assert!(reset.outgoing(log.clone(), now).is_empty());
    assert!(reset.outgoing(network.clone(), now).is_empty());
    let released = reset
        .answer(&json!({"id":i32::MAX,"sessionId":"A","result":{}}), now)
        .unwrap();
    assert_eq!(
        released.messages,
        vec![
            enable(1, "A"),
            json!({"id":i32::MAX - 1,"method":"Log.clear","sessionId":"A"})
        ]
    );
    let released = reset
        .answer(&json!({"id":i32::MAX - 1,"sessionId":"A","result":{}}), now)
        .unwrap();
    assert_eq!(released.messages, vec![log, network]);
    assert_eq!(reset.deadline(), None);
}
