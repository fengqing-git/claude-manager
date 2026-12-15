//! Lays out `api.json` so that each function, field, case and event is one line, and a change
//! shows as the lines it touches.

use serde::Serialize;

pub fn text(value: &impl Serialize) -> Result<String, serde_json::Error> {
    let compact = serde_json::to_string(value)?;
    let mut text = String::new();
    push(&mut text, &compact, 0);
    text.push('\n');
    Ok(text)
}

/// Writes a value of compact JSON. Whatever holds a list of objects gets a line for each of its
/// members; the rest stays as it is.
fn push(text: &mut String, value: &str, depth: usize) {
    let following = structure(value).skip(1);
    let is_spread = structure(value)
        .zip(following)
        .any(|((_, this), (_, next))| (this, next) == ('[', '{'));
    if !is_spread {
        text.push_str(value);
        return;
    }
    let last = value.len() - 1;
    let is_object = value.starts_with('{');
    text.push_str(&value[..1]);
    for (index, member) in members(&value[1..last]).into_iter().enumerate() {
        if index > 0 {
            text.push(',');
        }
        push_line(text, depth + 1);
        match member.split_once("\":") {
            Some((key, value)) if is_object => {
                text.push_str(key);
                text.push_str("\": ");
                push(text, value, depth + 1);
            }
            _ => push(text, member, depth + 1),
        }
    }
    push_line(text, depth);
    text.push_str(&value[last..]);
}

fn push_line(text: &mut String, depth: usize) {
    text.push('\n');
    text.push_str(&"  ".repeat(depth));
}

/// What stands between the commas that are in no list, object or text of their own.
fn members(inside: &str) -> Vec<&str> {
    let mut members = Vec::new();
    let mut start = 0;
    let mut depth = 0;
    for (index, c) in structure(inside) {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                members.push(&inside[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    members.push(&inside[start..]);
    members
}

/// The characters that are in no text, with where they are.
fn structure(json: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut is_text = false;
    let mut is_escaped = false;
    json.char_indices().filter(move |&(_, c)| {
        let was_text = is_text;
        if is_escaped {
            is_escaped = false;
        } else if c == '\\' {
            is_escaped = true;
        } else if c == '"' {
            is_text = !is_text;
        }
        !was_text && c != '"'
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn gives_each_object_of_a_list_its_line() {
        let value = json!({
            "a": 1,
            "b": [{"c": ["x", "y"], "d": {"e": null}}, {"c": "of [{ and \"],\""}],
            "f": {"g": [{"h": true}]},
        });
        let text = text(&value).unwrap();
        assert_eq!(
            text,
            r#"{
  "a": 1,
  "b": [
    {"c":["x","y"],"d":{"e":null}},
    {"c":"of [{ and \"],\""}
  ],
  "f": {
    "g": [
      {"h":true}
    ]
  }
}
"#
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            value
        );
    }
}
