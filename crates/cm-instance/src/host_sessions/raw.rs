use super::records::{Rejection, rejected};
use serde_json::Value;
use std::io;
use std::path::Path;

pub(super) fn mapped(raw: &[u8], value: &mut Value, guest: bool) -> io::Result<Vec<u8>> {
    let replacements = map_value(value, guest)?;
    if replacements.is_empty() {
        return Ok(raw.to_vec());
    }
    replace(raw, &replacements)
}

pub(super) fn map_value(
    value: &mut Value,
    guest: bool,
) -> io::Result<Vec<(&'static str, Vec<u8>)>> {
    let mut replacements = Vec::new();
    for key in ["cwd", "projectPath"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            let replacement = if guest {
                crate::guest_path::guest_path(Path::new(text))
            } else {
                crate::guest_path::host_path(text).and_then(|path| path.to_str().map(str::to_owned))
            };
            if let Some(replacement) = replacement.filter(|replacement| replacement != text) {
                replacements.push((
                    key,
                    serde_json::to_vec(&replacement).map_err(io::Error::other)?,
                ));
                value[key] = Value::String(replacement);
            }
        }
    }
    Ok(replacements)
}

pub(super) fn replace(raw: &[u8], replacements: &[(&str, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let mut output = Vec::with_capacity(raw.len());
    let mut cursor = raw
        .iter()
        .position(|byte| *byte == b'{')
        .ok_or_else(|| rejected(Rejection::Invalid))?
        + 1;
    let mut copied = 0;
    loop {
        whitespace(raw, &mut cursor);
        if raw.get(cursor) == Some(&b'}') {
            break;
        }
        let key_start = cursor;
        string_end(raw, &mut cursor)?;
        let key: String = serde_json::from_slice(&raw[key_start..cursor])
            .map_err(|_| rejected(Rejection::Invalid))?;
        whitespace(raw, &mut cursor);
        if raw.get(cursor) != Some(&b':') {
            return Err(rejected(Rejection::Invalid));
        }
        cursor += 1;
        whitespace(raw, &mut cursor);
        let start = cursor;
        value_end(raw, &mut cursor)?;
        if let Some((_, replacement)) = replacements.iter().find(|(name, _)| *name == key) {
            output.extend_from_slice(&raw[copied..start]);
            output.extend_from_slice(replacement);
            copied = cursor;
        }
        whitespace(raw, &mut cursor);
        match raw.get(cursor) {
            Some(b',') => cursor += 1,
            Some(b'}') => break,
            _ => return Err(rejected(Rejection::Invalid)),
        }
    }
    output.extend_from_slice(&raw[copied..]);
    Ok(output)
}
fn whitespace(raw: &[u8], cursor: &mut usize) {
    while raw.get(*cursor).is_some_and(u8::is_ascii_whitespace) {
        *cursor += 1;
    }
}
fn string_end(raw: &[u8], cursor: &mut usize) -> io::Result<()> {
    if raw.get(*cursor) != Some(&b'"') {
        return Err(rejected(Rejection::Invalid));
    }
    *cursor += 1;
    while let Some(byte) = raw.get(*cursor) {
        *cursor += 1;
        match byte {
            b'\\' => *cursor += 1,
            b'"' => return Ok(()),
            _ => {}
        }
    }
    Err(rejected(Rejection::Invalid))
}
fn value_end(raw: &[u8], cursor: &mut usize) -> io::Result<()> {
    if raw.get(*cursor) == Some(&b'"') {
        return string_end(raw, cursor);
    }
    let mut depth = 0_usize;
    while let Some(byte) = raw.get(*cursor) {
        match byte {
            b'"' => string_end(raw, cursor)?,
            b'{' | b'[' => {
                depth += 1;
                *cursor += 1;
            }
            b'}' | b']' if depth > 0 => {
                depth -= 1;
                *cursor += 1;
            }
            b'}' | b',' if depth == 0 => return Ok(()),
            _ => *cursor += 1,
        }
    }
    Err(rejected(Rejection::Invalid))
}
