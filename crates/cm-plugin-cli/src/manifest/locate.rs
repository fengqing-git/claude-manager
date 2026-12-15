//! The line of `cm-plugin.json` each JSON Pointer of it starts on, to show people where a
//! problem is. Reads any text without failing: what is not JSON just has fewer lines.

use std::collections::BTreeMap;

/// Every pointer of the document with its line, from 1.
pub fn lines(text: &str) -> BTreeMap<String, usize> {
    let mut locator = Locator {
        text,
        at: 0,
        line: 1,
        lines: BTreeMap::new(),
    };
    locator.value(String::new(), 0);
    locator.lines
}

/// The line of `pointer`, or of the nearest object or list around it that is there.
pub fn line(lines: &BTreeMap<String, usize>, pointer: &str) -> Option<usize> {
    let mut pointer = pointer;
    loop {
        if let Some(line) = lines.get(pointer) {
            return Some(*line);
        }
        pointer = &pointer[..pointer.rfind('/')?];
    }
}

const MAX_DEPTH: usize = 64;

struct Locator<'a> {
    text: &'a str,
    at: usize,
    line: usize,
    lines: BTreeMap<String, usize>,
}

impl Locator<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b'\n' => self.line += 1,
                b' ' | b'\t' | b'\r' => {}
                _ => return,
            }
            self.at += 1;
        }
    }

    fn value(&mut self, pointer: String, depth: usize) {
        self.space();
        self.lines.entry(pointer.clone()).or_insert(self.line);
        match self.peek() {
            Some(b'{') if depth < MAX_DEPTH => {
                self.at += 1;
                loop {
                    self.space();
                    match self.peek() {
                        Some(b'}') => {
                            self.at += 1;
                            return;
                        }
                        Some(b',') => self.at += 1,
                        Some(b'"') => {
                            let key = self.string();
                            self.space();
                            if self.peek() != Some(b':') {
                                return;
                            }
                            self.at += 1;
                            let key = key.replace('~', "~0").replace('/', "~1");
                            self.value(format!("{pointer}/{key}"), depth + 1);
                        }
                        _ => return,
                    }
                }
            }
            Some(b'[') if depth < MAX_DEPTH => {
                self.at += 1;
                let mut index = 0;
                loop {
                    self.space();
                    match self.peek() {
                        Some(b']') => {
                            self.at += 1;
                            return;
                        }
                        Some(b',') => self.at += 1,
                        Some(b'}' | b':') | None => return,
                        Some(_) => {
                            let before = self.at;
                            self.value(format!("{pointer}/{index}"), depth + 1);
                            index += 1;
                            if self.at == before {
                                return;
                            }
                        }
                    }
                }
            }
            Some(b'"') => {
                self.string();
            }
            Some(_) => {
                while let Some(byte) = self.peek() {
                    if matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                        break;
                    }
                    self.at += 1;
                }
            }
            None => {}
        }
    }

    /// The string that starts at the current quote, decoded when it can be.
    fn string(&mut self) -> String {
        self.at += 1;
        let start = self.at;
        while let Some(byte) = self.peek() {
            match byte {
                b'\\' => self.at += 2,
                b'"' => break,
                b'\n' => {
                    self.line += 1;
                    self.at += 1;
                }
                _ => self.at += 1,
            }
        }
        let end = self.at.min(self.text.len());
        let raw = self.text.get(start..end).unwrap_or_default();
        self.at += 1;
        serde_json::from_str(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_line_of_each_pointer() {
        let text = "{\n  \"slug\": \"x\",\n  \"permissions\": [\n    {\"scope\": \"ui\"},\n    {\n      \"scope\": \"network\"\n    }\n  ],\n  \"a/b\": [1, 2]\n}\n";
        let lines = lines(text);
        assert_eq!(lines[""], 1);
        assert_eq!(lines["/slug"], 2);
        assert_eq!(lines["/permissions"], 3);
        assert_eq!(lines["/permissions/0/scope"], 4);
        assert_eq!(lines["/permissions/1/scope"], 6);
        assert_eq!(lines["/a~1b/1"], 9);
        assert_eq!(line(&lines, "/permissions/1/why/en"), Some(5));
        assert_eq!(line(&lines, "/nothing"), Some(1));
    }

    #[test]
    fn reads_anything() {
        for text in ["", "{", "[}", "{\"a\" 1}", "[[[[", "{\"a\": [1,}", "\"open"] {
            let _ = lines(text);
        }
    }
}
