//! What an MCP server answers with where a person first has to open a page of it, such as its
//! sign-in (its error -32042): Codex gives it on as the JSON it came as.

use std::borrow::Cow;
use std::ops::Range;

use serde::Deserialize;
use serde_json::Deserializer;

const KEY: &str = r#""elicitations""#;
/// Any program may be the server: no more is read than one says that means it.
const MAX_LISTS: usize = 16;
const MAX_PAGES: usize = 32;

/// One page that somebody is asked to open.
#[derive(Deserialize)]
struct Asked<'a> {
    #[serde(borrow, default)]
    url: Cow<'a, str>,
}

/// Where the addresses of the first of those pages stand in `words`, in turn; none where they
/// cannot be read for certain.
pub(super) fn pages_in(words: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut done = 0;
    for _ in 0..MAX_LISTS {
        let Some(at) = words[done..].find(KEY) else {
            break;
        };
        done += at + KEY.len();
        let Some(list) = words[done..].trim_start().strip_prefix(':') else {
            continue;
        };
        let mut lists = Deserializer::from_str(list).into_iter::<Vec<Asked<'_>>>();
        let Some(Ok(asked)) = lists.next() else {
            continue;
        };
        done = words.len() - list.len() + lists.byte_offset();
        let places = asked.iter().filter_map(|one| match one.url {
            Cow::Borrowed(url) => place_of(url, words),
            // One that JSON writes in another way is as any other address.
            Cow::Owned(_) => None,
        });
        found.extend(places.take(MAX_PAGES - found.len()));
    }
    found
}

/// Where `url`, a part of `words`, stands there.
fn place_of(url: &str, words: &str) -> Option<Range<usize>> {
    let start = url.as_ptr().addr() - words.as_ptr().addr();
    let is_one = !url.is_empty() && !url.contains(char::is_whitespace);
    is_one.then(|| start..start + url.len())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn pages(words: &str) -> Vec<&str> {
        pages_in(words).into_iter().map(|at| &words[at]).collect()
    }

    #[test]
    fn every_page_of_the_list_is_found() {
        let one = "https://example.com/v1/sign-in?token=made-up";
        let other = "https://example.org/device";
        let list = format!(
            r#"{{"elicitations" : [{{"mode":"url","url":"{one}","message":"at {other}"}}, {{"url": "{other}"}}, {{"mode":"form"}}]}}"#
        );
        assert_eq!(pages(&format!("Sign in first({list})")), [one, other]);
        assert_eq!(pages(&format!("{list}, {list}")), [one, other, one, other]);
        let same = r#""elicitations":[{"url":"https://a.example"},{"url":"https://a.example"}]"#;
        assert_eq!(pages(same).len(), 2);
    }

    #[test]
    fn what_cannot_be_read_for_certain_has_none() {
        for words in [
            r#""elicitations":[{"mode":"url","url":"https://example.com/sign-in"#,
            r#""elicitations":{"url":"https://example.com/sign-in"}"#,
            r#""elicitations" [{"url":"https://example.com/sign-in"}]"#,
            r#""elicitations":[{"url":"https:\/\/example.com\/sign-in"}]"#,
            r#""elicitations":[{"url":"https://example.com/sign in"},{"url":""},{"url":7}]"#,
            r#""elicitations":[{"_meta":{"url":"https://example.com/sign-in"}}]"#,
            r#"{\"elicitations\":[{\"url\":\"https://example.com/sign-in\"}]}"#,
            r#""elicitations":[{"url":7},{"url":"https://example.com/sign-in"}]"#,
            r#"[{"url":"https://example.com/sign-in"}]"#,
            r#""elicitations""#,
        ] {
            assert_eq!(pages(words), [""; 0], "{words}");
        }
    }

    #[test]
    fn no_more_is_read_than_anybody_would_say() {
        let list = |pages: usize| {
            let one = r#"{"url":"https://example.com/sign-in"}"#;
            format!(r#""elicitations":[{}]"#, vec![one; pages].join(","))
        };
        assert_eq!(pages(&list(MAX_PAGES)).len(), MAX_PAGES);
        assert_eq!(pages(&list(10_000)).len(), MAX_PAGES);
        assert_eq!(pages(&vec![list(3); 1000].join(",")).len(), MAX_PAGES);
        let unread = r#""elicitations":[7]"#;
        let after = |lists: usize| format!("{},{}", vec![unread; lists].join(","), list(1));
        assert_eq!(pages(&after(MAX_LISTS - 1)).len(), 1);
        assert_eq!(pages(&after(MAX_LISTS)).len(), 0);
    }
}
