//! The tag patterns of history.py's `prompt_title`, matched by hand at one position so each
//! is linear and bounded like the patterns it stands for.

/// Bounds of the tag patterns, as history.py has them.
const MAX_TAG_NAME: usize = 100;
const MAX_TAG_REST: usize = 500;

/// `<name\b[^>]{0,500}>` at `at`, ignoring case; where it ends.
pub(crate) fn open_tag(text: &[char], at: usize, name: &str) -> Option<usize> {
    if text.get(at) != Some(&'<') || !starts_with_ignoring_case(text, at + 1, name) {
        return None;
    }
    let after = at + 1 + name.chars().count();
    if !is_boundary(text, after) {
        return None;
    }
    (after..text.len())
        .take(MAX_TAG_REST + 1)
        .find(|index| text[*index] == '>')
        .map(|index| index + 1)
}

/// The first `</name\s*>` from `from`: where it starts and ends.
pub(crate) fn closing_tag(
    text: &[char],
    from: usize,
    name: &str,
    is_ignoring_case: bool,
) -> Option<(usize, usize)> {
    let length = name.chars().count();
    (from..text.len()).find_map(|start| {
        if text[start] != '<' || text.get(start + 1) != Some(&'/') {
            return None;
        }
        let is_named = if is_ignoring_case {
            starts_with_ignoring_case(text, start + 2, name)
        } else {
            name.chars()
                .enumerate()
                .all(|(offset, wanted)| text.get(start + 2 + offset) == Some(&wanted))
        };
        if !is_named {
            return None;
        }
        let mut end = start + 2 + length;
        while text.get(end).is_some_and(|c| c.is_whitespace()) {
            end += 1;
        }
        (text.get(end) == Some(&'>')).then_some((start, end + 1))
    })
}

pub(crate) fn starts_with_ignoring_case(text: &[char], at: usize, wanted: &str) -> bool {
    wanted.chars().enumerate().all(|(offset, wanted)| {
        text.get(at + offset)
            .is_some_and(|found| found.to_ascii_lowercase() == wanted)
    })
}

/// `\s*<([A-Za-z][\w:.-]{0,100})\b[^<>]{0,500}>[\s\S]*?</\1\s*>` at `at`: a block such as
/// `<context>…</context>`; where it ends. A longer name is tried first, as the pattern would.
pub(crate) fn leading_block(text: &[char], at: usize) -> Option<usize> {
    let start = skip_spaces(text, at);
    if text.get(start) != Some(&'<') || !text.get(start + 1).is_some_and(char::is_ascii_alphabetic)
    {
        return None;
    }
    let name_start = start + 1;
    let longest = name_end(text, name_start + 1);
    for end in (name_start + 1..=longest).rev() {
        if !is_boundary(text, end) {
            continue;
        }
        let Some(closed) = (end..text.len())
            .take(MAX_TAG_REST + 1)
            .find(|index| matches!(text[*index], '<' | '>'))
            .filter(|index| text[*index] == '>')
        else {
            continue;
        };
        let name: String = text[name_start..end].iter().collect();
        if let Some((_, block_end)) = closing_tag(text, closed + 1, &name, false) {
            return Some(block_end);
        }
    }
    None
}

/// `\s*(?:</?[A-Za-z][\w:.-]{0,100}(?:\s[^<>]{0,500})?/?>|<\?[^>]{0,500}\?>|<!--[\s\S]*?-->)`
/// at `at`: a lone tag where a line starts; where it ends.
pub(crate) fn leading_tag(line: &[char], at: usize) -> Option<usize> {
    let start = skip_spaces(line, at);
    if line.get(start) != Some(&'<') {
        return None;
    }
    match line.get(start + 1) {
        Some('?') => {
            let close = (start + 2..line.len()).find(|index| line[*index] == '>')?;
            let mark = close.checked_sub(1).filter(|mark| *mark >= start + 2)?;
            (line[mark] == '?' && mark - (start + 2) <= MAX_TAG_REST).then_some(close + 1)
        }
        Some('!') => {
            if line.get(start + 2) != Some(&'-') || line.get(start + 3) != Some(&'-') {
                return None;
            }
            (start + 4..line.len())
                .find(|index| line[*index..].starts_with(&['-', '-', '>']))
                .map(|index| index + 3)
        }
        _ => tag_end(line, start),
    }
}

/// `</?[A-Za-z][\w:.-]{0,100}(?:\s[^<>]{0,500})?/?>` at `at`; where it ends.
pub(crate) fn tag_end(text: &[char], at: usize) -> Option<usize> {
    if text.get(at) != Some(&'<') {
        return None;
    }
    let mut position = at + 1;
    if text.get(position) == Some(&'/') {
        position += 1;
    }
    if !text.get(position).is_some_and(char::is_ascii_alphabetic) {
        return None;
    }
    let position = name_end(text, position + 1);
    match text.get(position) {
        Some('>') => Some(position + 1),
        Some('/') if text.get(position + 1) == Some(&'>') => Some(position + 2),
        Some(space) if space.is_whitespace() => {
            let rest = position + 1;
            let mut end = rest;
            while end < text.len() && end - rest < MAX_TAG_REST && !matches!(text[end], '<' | '>') {
                end += 1;
            }
            if text.get(end) == Some(&'>') {
                Some(end + 1)
            } else if end - rest == MAX_TAG_REST
                && text.get(end) == Some(&'/')
                && text.get(end + 1) == Some(&'>')
            {
                Some(end + 2)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Just past `[\w:.-]{0,100}` from `from`.
pub(crate) fn name_end(text: &[char], from: usize) -> usize {
    let mut end = from;
    while end < text.len() && end - from < MAX_TAG_NAME && is_name_char(text[end]) {
        end += 1;
    }
    end
}

pub(crate) fn skip_spaces(text: &[char], from: usize) -> usize {
    let mut at = from;
    while text.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// `\b` at `at`: a word character on one side only.
pub(crate) fn is_boundary(text: &[char], at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|index| text.get(index));
    before.is_some_and(|c| is_word(*c)) != text.get(at).is_some_and(|c| is_word(*c))
}

pub(crate) fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

pub(crate) fn is_name_char(character: char) -> bool {
    is_word(character) || matches!(character, ':' | '.' | '-')
}
