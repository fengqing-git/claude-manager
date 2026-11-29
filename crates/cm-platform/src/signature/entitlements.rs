//! The entitlements plist that `codesign --entitlements - --xml` prints, read just far enough
//! to list its top-level keys.

use std::collections::BTreeMap;

/// About three times the longest list in macOS 27, which has 310 entitlements.
const MAX_ENTITLEMENTS: usize = 1024;

/// The keys of the top-level dictionary, with boolean values kept. Empty output means no
/// entitlements; `None` means the output is not a property list holding a dictionary.
pub(super) fn parse_entitlements(xml: &[u8]) -> Option<BTreeMap<String, Option<bool>>> {
    let xml = std::str::from_utf8(xml).ok()?;
    if xml.trim().is_empty() {
        return Some(BTreeMap::new());
    }
    let mut tokens = Tokens { rest: xml };
    if tokens.next_tag()? != Token::Open("plist") {
        return None;
    }
    let entitlements = match tokens.next_tag()? {
        Token::Empty("dict") => BTreeMap::new(),
        Token::Open("dict") => tokens.dict_entries()?,
        _ => return None,
    };
    if tokens.next_tag()? != Token::Close("plist") || !tokens.rest.trim().is_empty() {
        return None;
    }
    Some(entitlements)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Open(&'a str),
    Close(&'a str),
    /// A self-closing tag such as `<true/>`.
    Empty(&'a str),
    /// Text between tags, with entities not yet decoded.
    Text(&'a str),
}

/// Splits XML into tags and text. Only what codesign prints is understood: no comments, CDATA
/// sections, or `>` inside attribute values.
struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    /// Ends at the end of the input, or early at a tag that is never closed.
    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let text_len = self.rest.find('<').unwrap_or(self.rest.len());
            if text_len > 0 {
                let (text, rest) = self.rest.split_at(text_len);
                self.rest = rest;
                return Some(Token::Text(text));
            }
            let (tag, rest) = self.rest.strip_prefix('<')?.split_once('>')?;
            self.rest = rest;
            // The XML declaration and the document type say nothing about the contents.
            if tag.starts_with('?') || tag.starts_with("!DOCTYPE ") {
                continue;
            }
            return Some(match (tag.strip_prefix('/'), tag.strip_suffix('/')) {
                (Some(name), _) => Token::Close(name.trim_end()),
                (None, Some(tag)) => Token::Empty(element_name(tag)),
                (None, None) => Token::Open(element_name(tag)),
            });
        }
    }
}

impl<'a> Tokens<'a> {
    /// The next token, skipping whitespace between tags.
    fn next_tag(&mut self) -> Option<Token<'a>> {
        self.find(|token| !matches!(token, Token::Text(text) if text.trim().is_empty()))
    }

    /// The entries of a dictionary whose start tag was just read, with boolean values kept.
    fn dict_entries(&mut self) -> Option<BTreeMap<String, Option<bool>>> {
        let mut entries = BTreeMap::new();
        loop {
            let key = match self.next_tag()? {
                Token::Close("dict") => return Some(entries),
                Token::Open("key") => self.key_text()?,
                _ => return None,
            };
            let value = match self.next_tag()? {
                Token::Empty("true") => Some(true),
                Token::Empty("false") => Some(false),
                // A key where a value belongs: the previous key has none.
                Token::Empty("key") | Token::Open("key") => return None,
                Token::Empty(_) => None,
                Token::Open(name) => {
                    self.skip_element(name)?;
                    None
                }
                Token::Close(_) | Token::Text(_) => return None,
            };
            if entries.len() == MAX_ENTITLEMENTS || entries.contains_key(&key) {
                return None;
            }
            entries.insert(key, value);
        }
    }

    /// The text of a `<key>` element whose start tag was just read, with entities decoded.
    fn key_text(&mut self) -> Option<String> {
        let text = match self.next()? {
            Token::Close("key") => return Some(String::new()),
            Token::Text(text) => text,
            _ => return None,
        };
        if self.next()? != Token::Close("key") {
            return None;
        }
        decode_entities(text)
    }

    /// Skips the rest of an element whose start tag was just read, checking that what it
    /// contains is properly nested.
    fn skip_element(&mut self, name: &'a str) -> Option<()> {
        let mut open = vec![name];
        while let Some(&innermost) = open.last() {
            match self.next()? {
                Token::Open(name) => open.push(name),
                Token::Close(name) if name == innermost => {
                    open.pop();
                }
                Token::Close(_) => return None,
                Token::Empty(_) | Token::Text(_) => {}
            }
        }
        Some(())
    }
}

/// The element name at the start of a tag, without attributes.
fn element_name(tag: &str) -> &str {
    tag.split_ascii_whitespace().next().unwrap_or_default()
}

/// Replaces the predefined XML entities; `None` for any other use of `&`.
fn decode_entities(text: &str) -> Option<String> {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        let (entity, after) = after.split_once(';')?;
        decoded.push_str(before);
        decoded.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => return None,
        });
        rest = after;
    }
    decoded.push_str(rest);
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What codesign prints before the dictionary, all on one line.
    const PROLOG: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "#,
        r#""https://www.apple.com/DTDs/PropertyList-1.0.dtd">"#,
        r#"<plist version="1.0">"#,
    );
    /// codesign's rendering of entitlements with nested, list, number, and escaped entries.
    const MIXED_ENTITLEMENTS: &str = concat!(
        "<dict>",
        "<key>com.apple.security.virtualization</key><true/>",
        "<key>com.example.empty</key><array></array>",
        "<key>com.example.list</key><array><string>a &amp; b</string><false/></array>",
        "<key>com.example.nested</key><dict>",
        "<key>com.apple.security.hypervisor</key><true/>",
        "<key>inner</key><dict><key>deep</key>",
        "<array><dict></dict><string>x</string></array></dict>",
        "</dict>",
        "<key>com.example.number</key><integer>7</integer>",
        "<key>com.example.off</key><false/>",
        "<key>com.example.tom &amp; jerry &lt;3&gt; &quot;q&quot; &apos;a&apos;</key>",
        "<string>v</string>",
        "</dict></plist>\n",
    );

    /// codesign's output for a program whose entitlements are `dict`.
    fn plist(dict: &str) -> String {
        format!("{PROLOG}{dict}</plist>\n")
    }

    #[test]
    fn keeps_top_level_entitlements_and_skips_nested_values() {
        let xml = format!("{PROLOG}{MIXED_ENTITLEMENTS}");
        let expected = BTreeMap::from([
            ("com.apple.security.virtualization".to_owned(), Some(true)),
            ("com.example.empty".to_owned(), None),
            ("com.example.list".to_owned(), None),
            ("com.example.nested".to_owned(), None),
            ("com.example.number".to_owned(), None),
            ("com.example.off".to_owned(), Some(false)),
            (r#"com.example.tom & jerry <3> "q" 'a'"#.to_owned(), None),
        ]);
        assert_eq!(parse_entitlements(xml.as_bytes()), Some(expected));
    }

    #[test]
    fn accepts_empty_and_indented_entitlements() {
        assert_eq!(parse_entitlements(b""), Some(BTreeMap::new()));
        assert_eq!(parse_entitlements(b"\n"), Some(BTreeMap::new()));
        let empty = plist("<dict/>");
        assert_eq!(parse_entitlements(empty.as_bytes()), Some(BTreeMap::new()));
        let indented = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<plist version=\"1.0\">\n",
            "<dict>\n",
            "\t<key>com.apple.security.virtualization</key>\n",
            "\t<true/>\n",
            "</dict>\n",
            "</plist>\n",
        );
        let expected =
            BTreeMap::from([("com.apple.security.virtualization".to_owned(), Some(true))]);
        assert_eq!(parse_entitlements(indented.as_bytes()), Some(expected));
    }

    #[test]
    fn rejects_malformed_entitlements() {
        let dicts = [
            "<dict><key>a</key><true/>",
            "<dict><key>a</key></dict>",
            "<dict><key>a</key><key>b</key></dict>",
            "<dict><true/></dict>",
            "<dict>text<key>a</key><true/></dict>",
            "<dict><key>a</key><array><string>x</array></string></dict>",
            "<dict><key>a</key><array><string>x</string></dict>",
            "<dict><key>a &copy; b</key><true/></dict>",
            "<dict><key>a & b</key><true/></dict>",
            "<dict><key>a</key><true/><key>a</key><false/></dict>",
            "<dict><key>a</key><!-- note --><true/></dict>",
            "<array><true/></array>",
            "<dict><key>a</key><true",
        ];
        for dict in dicts {
            assert_eq!(parse_entitlements(plist(dict).as_bytes()), None, "{dict}");
        }
        let documents: [&[u8]; 4] = [
            b"not a property list",
            b"\xff\xfe<plist><dict></dict></plist>",
            b"<plist><dict></dict></plist> trailing",
            b"<dict></dict>",
        ];
        for document in documents {
            let parsed = parse_entitlements(document);
            assert_eq!(parsed, None, "{}", document.escape_ascii());
        }
    }

    #[test]
    fn limits_the_number_of_entitlements() {
        let plist_with = |count: usize| {
            let keys: String = (0..count)
                .map(|index| format!("<key>key{index}</key><true/>"))
                .collect();
            plist(&format!("<dict>{keys}</dict>"))
        };
        let at_limit = parse_entitlements(plist_with(MAX_ENTITLEMENTS).as_bytes());
        assert_eq!(at_limit.map(|keys| keys.len()), Some(MAX_ENTITLEMENTS));
        let over_limit = parse_entitlements(plist_with(MAX_ENTITLEMENTS + 1).as_bytes());
        assert_eq!(over_limit, None);
    }
}
