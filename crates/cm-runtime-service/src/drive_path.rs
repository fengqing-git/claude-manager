//! Folder paths below a local drive's root that Windows reads in only one way.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathProblem {
    NotLocal,
    TooLong,
    Ambiguous,
}

/// `value` as `X:\folder\…` without a trailing backslash, at most `limit` UTF-16 units long.
pub(crate) fn normalize(value: &str, limit: usize) -> Result<String, PathProblem> {
    let value = value.replace('/', "\\");
    let bytes = value.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(PathProblem::NotLocal);
    }
    let value = value.strip_suffix('\\').unwrap_or(&value);
    if value.encode_utf16().count() > limit {
        return Err(PathProblem::TooLong);
    }
    for component in value[3..].split('\\') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with(['.', ' '])
            || component
                .chars()
                .any(|ch| ch.is_control() || "<>:\"|?*".contains(ch))
            || reserved(component)
        {
            return Err(PathProblem::Ambiguous);
        }
    }
    Ok(value.to_owned())
}

fn reserved(component: &str) -> bool {
    let base = component
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}
