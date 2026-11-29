use super::*;
use serde_json::json;

fn frame(message: &str) -> Vec<u8> {
    format!(r#"{{"v":1,"channel":"local_services","message":{message}}}"#).into_bytes()
}

#[test]
fn accepts_only_the_three_fixed_methods_and_typed_parameters() {
    let mut ids = Requests::default();
    for message in [
        json!({"id":1,"method":"list","params":{}}),
        json!({"id":2,"method":"set","params":{"target":"guest","port":1,"enabled":true}}),
        json!({"id":3,"method":"remove","params":{"target":"host","port":65535}}),
    ] {
        validate_frame(&frame(&message.to_string())).unwrap();
        assert_eq!(ids.accept(&message).unwrap().id, message["id"]);
    }
}

#[test]
fn no_request_can_select_an_account_address_or_extra_parameter() {
    for message in [
        json!({"id":1,"method":"list","params":{"instance":"other"}}),
        json!({"id":1,"method":"list","params":{},"account":"other"}),
        json!({"id":1,"method":"set","params":{"target":"guest","port":80,"enabled":true,"url":"http://other"}}),
        json!({"id":1,"method":"set","params":{"target":"guest","port":80,"enabled":true,"address":"127.0.0.2"}}),
        json!({"id":1,"method":"set","params":{"target":"HOST","port":80,"enabled":true}}),
        json!({"id":1,"method":"remove","params":{"target":"host","port":80,"enabled":false}}),
        json!({"id":1,"method":"clear","params":{}}),
        json!({"id":1,"method":"list","params":null}),
    ] {
        assert!(validate_frame(&frame(&message.to_string())).is_err());
    }
}

#[test]
fn ports_switches_and_request_ids_never_coerce_types() {
    for value in [json!(0), json!(-1), json!(1.0), json!(65536), json!("80")] {
        let request =
            json!({"id":1,"method":"set","params":{"target":"guest","port":value,"enabled":true}});
        assert!(validate_frame(&frame(&request.to_string())).is_err());
    }
    for value in [
        json!(0),
        json!(-1),
        json!(1.0),
        json!("1"),
        json!(MAX_ID + 1),
    ] {
        let request = json!({"id":value,"method":"list","params":{}});
        assert!(validate_frame(&frame(&request.to_string())).is_err());
    }
    for value in [json!(0), json!("true"), Value::Null] {
        let request =
            json!({"id":1,"method":"set","params":{"target":"guest","port":80,"enabled":value}});
        assert!(validate_frame(&frame(&request.to_string())).is_err());
    }
}

#[test]
fn duplicate_keys_are_rejected_before_value_parsing_discards_them() {
    for raw in [
        r#"{"v":1,"v":1,"channel":"local_services","message":{"id":1,"method":"list","params":{}}}"#,
        r#"{"v":1,"channel":"local_services","message":{"id":1,"id":2,"method":"list","params":{}}}"#,
        r#"{"v":1,"channel":"local_services","message":{"id":1,"method":"list","method":"remove","params":{}}}"#,
        r#"{"v":1,"channel":"local_services","message":{"id":1,"method":"set","params":{"target":"guest","port":80,"port":81,"enabled":true}}}"#,
    ] {
        assert!(validate_frame(raw.as_bytes()).is_err());
    }
}

#[test]
fn raw_body_and_outer_frame_limits_include_whitespace() {
    let padded = format!(
        r#"{{"id":1,"method":"list","params":{{ {} }}}}"#,
        " ".repeat(REQUEST_LIMIT)
    );
    assert!(validate_frame(&frame(&padded)).is_err());
    let padded = format!(
        "{}{}",
        " ".repeat(FRAME_LIMIT),
        String::from_utf8(frame(r#"{"id":1,"method":"list","params":{}}"#)).unwrap()
    );
    assert!(validate_frame(padded.as_bytes()).is_err());
}

#[test]
fn ids_are_monotonic_and_never_reused_after_completion() {
    let mut ids = Requests::default();
    assert_eq!(
        ids.accept(&json!({"id":7,"method":"list","params":{}}))
            .unwrap()
            .id,
        7
    );
    assert!(
        ids.accept(&json!({"id":7,"method":"list","params":{}}))
            .is_err()
    );
    assert!(
        ids.accept(&json!({"id":6,"method":"list","params":{}}))
            .is_err()
    );
    assert_eq!(
        ids.accept(&json!({"id":MAX_ID,"method":"list","params":{}}))
            .unwrap()
            .id,
        MAX_ID
    );
}
