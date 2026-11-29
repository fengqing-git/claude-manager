use super::super::Kind;
use super::*;

fn fixture() -> Frames {
    Frames::new(
        "parent",
        &[Expected {
            kind: Kind::Iframe,
            url: "http://host.cm.localhost:32145/cm-local-owned/frame".into(),
        }],
        101,
    )
}

fn attached(parent: &str, kind: &str) -> Value {
    json!({"sessionId":parent,"method":"Target.attachedToTarget","params":{
        "sessionId":"child","waitingForDebugger":true,"targetInfo":{
            "targetId":"frame","type":kind,"url":"about:blank"}}})
}

#[test]
fn only_the_owned_parent_can_attach_an_iframe_for_diagnostics() {
    let mut frames = fixture();
    assert!(
        frames
            .feed(&attached("foreign", "iframe"))
            .unwrap()
            .is_empty()
    );
    assert!(
        frames
            .feed(&attached("parent", "service_worker"))
            .unwrap()
            .is_empty()
    );
    assert!(frames.children.is_empty());
    let commands = frames.feed(&attached("parent", "iframe")).unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(
        commands[0],
        json!({"id":101,"sessionId":"child","method":"Page.enable","params":{}})
    );
    assert_eq!(commands[1]["method"], "Network.enable");
    assert_eq!(frames.report()["diagnostic_only"], true);
    assert!(frames.feed(&attached("parent", "iframe")).is_err());
}

#[test]
fn domain_replies_require_the_attached_session_and_never_become_denials() {
    let mut frames = fixture();
    frames.feed(&attached("parent", "iframe")).unwrap();
    assert!(!frames.ready());
    assert!(
        frames
            .feed(&json!({"id":101,"sessionId":"foreign","result":{}}))
            .is_err()
    );
    let mut frames = fixture();
    frames.feed(&attached("parent", "iframe")).unwrap();
    let early = frames
        .feed(&json!({"id":101,"sessionId":"child","result":{}}))
        .unwrap();
    assert!(early.is_empty());
    let resume = frames
        .feed(&json!({"id":102,"sessionId":"child","result":{}}))
        .unwrap();
    assert_eq!(
        resume,
        vec![
            json!({"id":103,"sessionId":"child","method":"Runtime.runIfWaitingForDebugger","params":{}})
        ]
    );
    assert!(!frames.resumed.contains("child"));
    frames
        .feed(&json!({"id":103,"sessionId":"child","result":{}}))
        .unwrap();
    assert!(frames.resumed.contains("child"));
    assert!(frames.ready());
    assert_eq!(frames.report()["pending_domain_replies"], 0);
    assert_eq!(frames.report()["diagnostic_only"], true);
}

#[test]
fn requested_navigation_is_distinct_from_an_unreachable_error_document() {
    let mut frames = fixture();
    let url = "http://host.cm.localhost:32145/cm-local-owned/frame";
    frames
        .feed(
            &json!({"sessionId":"parent","method":"Page.frameRequestedNavigation",
        "params":{"frameId":"frame","url":url,"reason":"scriptInitiated"}}),
        )
        .unwrap();
    frames
        .feed(
            &json!({"sessionId":"parent","method":"Page.frameNavigated","params":{
        "frame":{"id":"frame","url":"chrome-error://chromewebdata/","unreachableUrl":url}}}),
        )
        .unwrap();
    let report = frames.report();
    assert_eq!(report["events"][0]["owned_url_field"], "url");
    assert_eq!(
        report["events"][1]["owned_url_field"],
        "frame.unreachableUrl"
    );
    assert_eq!(report["events"][1]["committed_url_class"], "opaque_error");
    assert_eq!(report["diagnostic_only"], true);
}

#[test]
fn unrelated_payloads_are_omitted_and_event_count_is_bounded() {
    let mut frames = fixture();
    let event = json!({"sessionId":"parent","method":"Page.frameAttached",
        "params":{"frameId":"frame","parentFrameId":"main","body":"must-not-appear"}});
    for _ in 0..64 {
        frames.feed(&event).unwrap();
    }
    assert!(frames.feed(&event).is_err());
    assert!(!frames.report().to_string().contains("must-not-appear"));
    let mut frames = fixture();
    let mut event = attached("parent", "iframe");
    event["params"]["targetInfo"]["url"] = "http://foreign.invalid/private".into();
    assert!(frames.feed(&event).is_err());
}

#[test]
fn matching_network_request_ids_are_scoped_to_their_owned_sessions() {
    let mut matcher = super::super::Matcher::new(&[
        Expected {
            kind: Kind::Fetch,
            url: "http://host.cm.localhost:32145/cm-local-owned/a".into(),
        },
        Expected {
            kind: Kind::Fetch,
            url: "http://host.cm.localhost:32145/cm-local-owned/b".into(),
        },
    ])
    .unwrap();
    for session in ["a", "b"] {
        matcher
            .feed(
                &json!({"sessionId":session,"method":"Network.requestWillBeSent",
            "params":{"requestId":"same","type":"Fetch","request":{"method":"GET",
                "url":format!("http://host.cm.localhost:32145/cm-local-owned/{session}")}}}),
            )
            .unwrap();
    }
    for session in ["foreign", "a"] {
        matcher
            .feed(
                &json!({"sessionId":session,"method":"Network.loadingFailed",
            "params":{"requestId":"same","errorText":"net::ERR_NETWORK_ACCESS_DENIED"}}),
            )
            .unwrap();
        assert!(!matcher.complete());
    }
    matcher
        .feed(&json!({"sessionId":"b","method":"Network.loadingFailed",
        "params":{"requestId":"same","errorText":"net::ERR_NETWORK_ACCESS_DENIED"}}))
        .unwrap();
    assert!(matcher.complete());
}
