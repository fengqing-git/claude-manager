//! What a list may not show of a key that somebody wrote into a conversation, as the relay hides
//! the earlier ones (`EARLIER` of `apps/desktop/guest/agy/masks.py`): by the variable's name before
//! it, or as one of Google's. What was said keeps its words; only what it is called here goes
//! through this.

const HIDDEN: &str = "•••";
const VARIABLE: &str = "GEMINI_API_KEY";
const BEGINNINGS: [&str; 2] = ["AIza", "AQ."];
const SHORTEST: usize = 30;

/// `words` without any key.
pub fn without_keys(words: &str) -> String {
    let mut shown = String::with_capacity(words.len());
    let mut left = words;
    let mut before = None;
    while let Some(next) = left.chars().next() {
        let (kept, hidden) = match found(left, before) {
            Some((kept, hidden)) => (kept, hidden),
            None => (next.len_utf8(), 0),
        };
        shown.push_str(&left[..kept]);
        if hidden > 0 {
            shown.push_str(HIDDEN);
        }
        let (gone, rest) = left.split_at(kept + hidden);
        before = gone.chars().next_back();
        left = rest;
    }
    shown
}

/// How much stands before the key that `text` begins with, and how long the key is.
fn found(text: &str, before: Option<char>) -> Option<(usize, usize)> {
    if let Some(rest) = text.strip_prefix(VARIABLE) {
        let value = value_of(rest)?;
        let length = value_length(value);
        return (length > 0).then(|| (text.len() - value.len(), length));
    }
    if before.is_some_and(|before| is_of_key(before) || matches!(before, '+' | '/')) {
        return None;
    }
    let rest = BEGINNINGS.iter().find_map(|one| text.strip_prefix(one))?;
    let after = rest.trim_start_matches(is_of_key);
    let is_key = rest.len() - after.len() >= SHORTEST && !after.starts_with(['+', '/', '=']);
    is_key.then(|| (0, text.len() - after.len()))
}

/// What stands behind the variable's name, as a shell or as JSON has it.
fn value_of(rest: &str) -> Option<&str> {
    if let Some(value) = rest.strip_prefix('=') {
        return Some(unquoted(value));
    }
    let value = unquoted(rest).trim_start().strip_prefix(':')?;
    Some(unquoted(value.trim_start()))
}

/// Behind a quotation mark, if there is one.
fn unquoted(text: &str) -> &str {
    let text = text.trim_start_matches('\\');
    text.strip_prefix(['"', '\'']).unwrap_or(text)
}

fn is_of_key(one: char) -> bool {
    one.is_ascii_alphanumeric() || matches!(one, '_' | '-')
}

/// What could begin another command ends it.
fn value_length(value: &str) -> usize {
    let mut all = value.char_indices().peekable();
    while let Some((at, one)) = all.next() {
        let is_part = is_of_key(one)
            || "._~+/=!:@%,#^*?".contains(one)
            || (one == '$'
                && !all
                    .peek()
                    .is_some_and(|(_, next)| matches!(next, '(' | '{')));
        if !is_part {
            return at;
        }
    }
    value.len()
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::process::Command;

    use serde_json::json;

    use super::*;

    const MASKS: &str = include_str!("../../../../apps/desktop/guest/agy/masks.py");

    fn googles() -> String {
        format!("AIza{}", "Fake-".repeat(7))
    }

    #[test]
    fn a_key_is_hidden_and_the_words_around_it_stay() {
        let shown = |words: &str| without_keys(&words.replace("{}", &googles()));
        assert_eq!(shown("Rotate {} today"), "Rotate ••• today");
        let both = "GEMINI_API_KEY=plain-old-1 is refused, 鍵 {} too";
        assert_eq!(shown(both), "GEMINI_API_KEY=••• is refused, 鍵 ••• too");
        assert_eq!(shown("Fix the login"), "Fix the login");
    }

    /// Else a name would change with whoever wrote it down last: the list that is read in Linux,
    /// or the conversation that is open here.
    #[test]
    fn hides_just_what_the_relay_hides() {
        let later = format!("AQ.{}", "a-1_".repeat(9));
        let googles = googles();
        let short = &googles[..33];
        let samples = [
            format!(
                "{googles}, {later}; ({googles}) {short}. x{googles} /{later} {googles}/x {later}="
            ),
            format!("鍵{googles}鍵 \u{1f511}{later}\n{googles}{googles} {googles}.{later}"),
            r#"GEMINI_API_KEY=a:b!$1 GEMINI_API_KEY="two words" GEMINI_API_KEY='x'"#.to_owned(),
            r#"{\"GEMINI_API_KEY\": \"short\"} "GEMINI_API_KEY" : "x", GEMINI_API_KEY: 'us:er'"#
                .to_owned(),
            "GEMINI_API_KEY=$(it) GEMINI_API_KEY=${it} GEMINI_API_KEY=a$(it) GEMINI_API_KEY=a$"
                .to_owned(),
            "GEMINI_API_KEY GEMINI_API_KEY= GEMINI_API_KEY=;{it,x}|sh GEMINI_API_KEY:: x"
                .to_owned(),
            format!("GEMINI_API_KEY={googles};GEMINI_API_KEY=GEMINI_API_KEY=x GEMINI_API_KEY=\"\""),
            String::new(),
        ];
        let program = format!(
            "{MASKS}\nimport sys\nmasks = Masks('/nowhere')\nprint(json.dumps([masks.hidden(one) for one in json.loads(sys.argv[1])]))"
        );
        let mut python = Command::new("python3");
        python.args(["-I", "-c", &program, &json!(samples).to_string()]);
        let said = cm_platform::std_child_output(&mut python).unwrap();
        assert!(said.status.success(), "{said:?}");
        let relays: Vec<String> = serde_json::from_slice(&said.stdout).unwrap();
        assert_eq!(samples.map(|one| without_keys(&one)).to_vec(), relays);
    }
}
