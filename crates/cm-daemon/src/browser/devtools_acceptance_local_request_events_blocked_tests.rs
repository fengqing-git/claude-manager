use super::*;

fn blocked_event(kind: &str) -> Value {
    json!({"method":"Network.loadingFailed","params":{
        "requestId":"owned", "errorText":"", "blockedReason":"other",
        "canceled":false, "type":kind
    }})
}

#[test]
fn blink_subresource_block_requires_matching_type_reason_and_no_cancellation() {
    for (kind, resource) in [(Kind::Fetch, "Fetch"), (Kind::Image, "Image")] {
        let item = expected(kind, "subresource");
        let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
        matcher.feed(&started(&item, "owned")).unwrap();
        matcher.feed(&blocked_event(resource)).unwrap();
        assert!(matcher.complete());
        assert_eq!(matcher.states[0].error.as_deref(), Some(""));
        assert_eq!(matcher.states[0].blocked_reason.as_deref(), Some("other"));
        assert_eq!(matcher.states[0].canceled, Some(false));
    }
    let item = expected(Kind::Fetch, "fetch");
    for (field, value) in [
        ("type", json!("Image")),
        ("blockedReason", json!("csp")),
        ("blockedReason", Value::Null),
        ("canceled", json!(true)),
        ("canceled", Value::Null),
    ] {
        let mut matcher = Matcher::new(std::slice::from_ref(&item)).unwrap();
        matcher.feed(&started(&item, "owned")).unwrap();
        let mut event = blocked_event("Fetch");
        event["params"][field] = value;
        assert!(matcher.feed(&event).is_err(), "{field}");
        assert!(!matcher.complete());
    }
    let frame = expected(Kind::Iframe, "frame");
    let mut matcher = Matcher::new(std::slice::from_ref(&frame)).unwrap();
    matcher.feed(&started(&frame, "owned")).unwrap();
    assert!(matcher.feed(&blocked_event("Document")).is_err());
    assert!(!matcher.complete());
}
