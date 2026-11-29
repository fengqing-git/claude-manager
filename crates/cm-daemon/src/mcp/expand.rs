//! Claude Code's `${VAR}` and `${VAR:-default}` in MCP server settings, filled in from this
//! computer's environment as Claude Code on this computer would.

/// `text` with every `${…}` replaced. Names `lookup` does not know and that have no default
/// are left as written and added to `missing`.
pub(crate) fn expand(
    text: &str,
    lookup: &impl Fn(&str) -> Option<String>,
    missing: &mut Vec<String>,
) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start + 2..].find('}') else {
            break;
        };
        if length == 0 {
            result.push_str(&rest[..start + 2]);
            rest = &rest[start + 2..];
            continue;
        }
        let inner = &rest[start + 2..start + 2 + length];
        result.push_str(&rest[..start]);
        let (name, default) = match inner.split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (inner, None),
        };
        match lookup(name).or_else(|| default.map(str::to_owned)) {
            Some(value) => result.push_str(&value),
            None => {
                result.push_str(&rest[start..start + 3 + length]);
                if !missing.iter().any(|known| known == name) {
                    missing.push(name.to_owned());
                }
            }
        }
        rest = &rest[start + 3 + length..];
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> (String, Vec<String>) {
        let lookup = |name: &str| match name {
            "HOME" => Some("/Users/me".to_owned()),
            "EMPTY" => Some(String::new()),
            _ => None,
        };
        let mut missing = Vec::new();
        let expanded = expand(text, &lookup, &mut missing);
        (expanded, missing)
    }

    #[test]
    fn fills_in_names_and_defaults() {
        assert_eq!(run("${HOME}/bin").0, "/Users/me/bin");
        assert_eq!(run("a${HOME}b${HOME}c").0, "a/Users/meb/Users/mec");
        assert_eq!(run("${PORT:-3845}").0, "3845");
        assert_eq!(run("${HOME:-/tmp}").0, "/Users/me");
        assert_eq!(run("${EMPTY:-x}").0, "");
        assert_eq!(run("${PORT:-}").0, "");
        assert_eq!(run("${URL:-http://a:1/b}").0, "http://a:1/b");
    }

    #[test]
    fn leaves_unknown_names_and_reports_each_once() {
        assert_eq!(
            run("Bearer ${TOKEN} ${TOKEN} ${OTHER}"),
            (
                "Bearer ${TOKEN} ${TOKEN} ${OTHER}".to_owned(),
                vec!["TOKEN".to_owned(), "OTHER".to_owned()]
            )
        );
    }

    #[test]
    fn text_without_a_complete_reference_stays() {
        for text in ["plain", "$HOME", "${}", "${HOME", "price: $5", "}${"] {
            assert_eq!(run(text), (text.to_owned(), Vec::new()), "{text}");
        }
        assert_eq!(run("${}${HOME}").0, "${}/Users/me");
        assert_eq!(run("中文${HOME}中文").0, "中文/Users/me中文");
    }
}
