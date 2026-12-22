//! What can be told of a record too long to be read whole, such as a message with many
//! pictures, from its start alone.

use serde_json::Value;

/// Bytes of its start looked at: what a person wrote comes before the pictures.
const LOOKED_AT: usize = 1024 * 1024;

/// The fields and items that are there whole in the start of a record; `Null` when it says
/// nothing.
pub(crate) fn begun(record: &[u8]) -> Value {
    let start = &record[..record.len().min(LOOKED_AT)];
    let (mut open, mut end) = (Vec::new(), 0);
    let (mut is_text, mut is_escaped) = (false, false);
    for (at, byte) in start.iter().enumerate() {
        if is_text {
            is_text = is_escaped || *byte != b'"';
            is_escaped = !is_escaped && *byte == b'\\';
            continue;
        }
        match byte {
            b'"' => is_text = true,
            b',' => end = at,
            b'{' | b'[' => {
                open.push(if *byte == b'{' { b'}' } else { b']' });
                end = at + 1;
            }
            b'}' | b']' => {
                open.pop();
                end = at + 1;
            }
            _ => {}
        }
    }
    let mut whole = start[..end].to_vec();
    whole.extend(open.iter().rev());
    serde_json::from_slice(&whole).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_there_whole_is_kept() {
        for (start, expected) in [
            (
                r#"{"type":"user","message":{"content":[{"type":"text","text":"a, \"b\" ]}\\"},{"type":"image","source":{"media_type":"image/png","data":"iVBO"#,
                json!({"type": "user", "message": {"content": [
                    {"type": "text", "text": "a, \"b\" ]}\\"},
                    {"type": "image", "source": {"media_type": "image/png"}}
                ]}}),
            ),
            (r#"{"a":[1,2"#, json!({"a": [1]})),
            (r#"{"a":{"b":"#, json!({"a": {}})),
            (r#"{"a":{"b":1},"c"#, json!({"a": {"b": 1}})),
            (r#"{"a":"字"#, json!({})),
        ] {
            assert_eq!(begun(start.as_bytes()), expected, "{start}");
        }
        for damaged in ["", "words, and more", "]]}", r#"{"a" 1,"b":2"#] {
            assert_eq!(begun(damaged.as_bytes()), Value::Null, "{damaged}");
        }
    }

    #[test]
    fn only_the_start_is_looked_at() {
        let long = format!(r#"{{"a":1,"b":"{}","c":2,"d":3"#, "x".repeat(LOOKED_AT));
        assert_eq!(begun(long.as_bytes()), json!({"a": 1}));
    }
}
