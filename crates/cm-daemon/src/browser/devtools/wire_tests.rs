use super::*;

const GENERATION: &str = "0123456789abcdef0123456789abcdef";

fn event(index: u64, last: bool, bytes: &[u8]) -> Value {
    json!({"v":1,"event":"devtools","generation":GENERATION,
        "index":index,"last":last,"data":STANDARD.encode(bytes)})
}

#[test]
fn large_commands_keep_every_control_frame_below_the_existing_limit() {
    let message =
        json!({"id":42,"method":"Runtime.evaluate","params":{"expression":"x".repeat(CHUNK * 3)}});
    let frames = encode(GENERATION, &message).unwrap();
    assert!(frames.len() > 3);
    let mut assembly = Assembly::default();
    let mut output = None;
    for (index, frame) in frames.iter().enumerate() {
        assert!(frame.len() <= 65536);
        let mut value: Value = serde_json::from_slice(frame).unwrap();
        value.as_object_mut().unwrap().remove("op");
        value["event"] = json!("devtools");
        let Event::Data {
            index: decoded,
            last,
            bytes,
            ..
        } = decode(&value).unwrap()
        else {
            panic!("expected data");
        };
        assert_eq!(decoded, index as u64);
        output = assembly.push(decoded, last, &bytes).unwrap();
    }
    assert_eq!(output.unwrap(), message);
}

#[test]
fn rejects_ambiguous_fields_encodings_and_scalars() {
    let good = event(0, true, br#"{"id":1}"#);
    for invalid in [
        {
            let mut v = good.clone();
            v["index"] = json!(-1);
            v
        },
        {
            let mut v = good.clone();
            v["last"] = json!(1);
            v
        },
        {
            let mut v = good.clone();
            v["data"] = json!("e30");
            v
        },
        {
            let mut v = good.clone();
            v["data"] = json!(" e30=");
            v
        },
        {
            let mut v = good.clone();
            v["extra"] = Value::Null;
            v
        },
        {
            let mut v = good.clone();
            v["generation"] = json!("0123456789ABCDEF0123456789abcdef");
            v
        },
        event(0, false, &[]),
        event(0, true, &vec![0; CHUNK + 1]),
    ] {
        assert!(decode(&invalid).is_err());
    }
}

#[test]
fn rejects_reordered_partial_messages_and_non_object_payloads() {
    let mut assembly = Assembly::default();
    assert!(assembly.push(1, false, b"{").is_err());
    assert!(assembly.push(0, false, b"{").unwrap().is_none());
    assert!(assembly.push(0, true, b"}").is_err());
    let mut assembly = Assembly::default();
    assert!(assembly.push(0, true, b"[]").is_err());
    assert!(encode(GENERATION, &json!([])).is_err());
    assert!(encode("../../another-account", &json!({"id":1})).is_err());
}

#[test]
fn bounds_a_single_cdp_message_before_encoding_or_accumulating() {
    assert!(encode(GENERATION, &json!({"script":"x".repeat(INPUT_LIMIT)})).is_err());
    let mut assembly = Assembly::default();
    assembly.bytes.resize(OUTPUT_LIMIT, b' ');
    assert!(assembly.push(0, true, b"{}").is_err());
}
