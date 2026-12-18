//! What goes with a task's spec (`docs/crew.md`): the handbook's `##` sections a card or the
//! task names, and the parts a spec is expected to have.

use super::validate::is_same_name;

/// The parts a spec has when the card names none, each with the headings that stand for it.
const USUAL: [(&str, &[&str]); 5] = [
    (
        "why",
        &[
            "why",
            "context",
            "background",
            "goal",
            "为什么",
            "為什麼",
            "背景",
            "目的",
        ],
    ),
    (
        "do",
        &[
            "do",
            "what",
            "task",
            "to do",
            "要做",
            "做什么",
            "做什麼",
            "任务",
            "任務",
            "内容",
            "內容",
        ],
    ),
    (
        "verify",
        &[
            "verify",
            "verification",
            "test",
            "tests",
            "how to verify",
            "怎么验",
            "怎麼驗",
            "验证",
            "驗證",
            "验收",
            "驗收",
        ],
    ),
    (
        "don't touch",
        &[
            "don't touch",
            "don’t touch",
            "do not touch",
            "out of scope",
            "别动",
            "別動",
            "不要动",
            "不要動",
            "不要改",
        ],
    ),
    (
        "hand in",
        &[
            "hand in", "hand-in", "deliver", "report", "交件", "交付", "回报", "回報", "汇报",
            "匯報",
        ],
    ),
];

const HEADER: &str = "From the project's handbook:";

/// What of the handbook goes with a task.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::crew) struct Sections {
    /// The sections named, under a header; none when the handbook has none of them.
    pub(in crate::crew) text: Option<String>,
    /// The names the handbook has no section for.
    pub(in crate::crew) missing: Vec<String>,
    /// What did not fit, when not all of them did.
    pub(in crate::crew) cut: Option<Cut>,
}

/// The sections that did not go whole, and the bytes of them that did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Cut {
    /// The section the text ends in, part of it gone.
    pub(in crate::crew) short: Option<String>,
    /// The sections after it, gone whole.
    pub(in crate::crew) left_out: Vec<String>,
    /// Bytes of the sections' text that went.
    pub(in crate::crew) kept: usize,
    /// Bytes that did not.
    pub(in crate::crew) dropped: usize,
}

impl Cut {
    /// Which sections, in a few words: “A” was cut short and “B”, “C” were left out.
    pub(in crate::crew) fn sections_said(&self) -> String {
        let mut said = Vec::new();
        if let Some(short) = &self.short {
            said.push(format!("“{short}” was cut short"));
        }
        if !self.left_out.is_empty() {
            let names: Vec<String> = self
                .left_out
                .iter()
                .map(|name| format!("“{name}”"))
                .collect();
            let verb = if names.len() == 1 { "was" } else { "were" };
            said.push(format!("{} {verb} left out", names.join(", ")));
        }
        said.join(" and ")
    }

    /// What the member reads where the text stops: which sections, unless naming them would
    /// take more than half of `most`.
    fn note(&self, most: usize) -> String {
        let named = format!(
            "\n…(the rest did not fit: {}; ask the pilot for what you need of it)",
            self.sections_said()
        );
        if named.len() <= most / 2 {
            named
        } else {
            "\n…(the rest did not fit; ask the pilot for what you need of it)".to_owned()
        }
    }
}

/// The `##` sections of `handbook` that `wanted` names, at most `most` bytes of them, the
/// names it has no section for, and what did not fit.
pub(in crate::crew) fn sections(handbook: &str, wanted: &[String], most: usize) -> Sections {
    let found = split(handbook);
    let mut taken: Vec<usize> = Vec::new();
    let mut missing = Vec::new();
    for name in wanted {
        let name = name.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            continue;
        }
        let matches: Vec<usize> = found
            .iter()
            .enumerate()
            .filter(|(_, (title, _))| is_same_name(title, name))
            .map(|(index, _)| index)
            .collect();
        if matches.is_empty() {
            missing.push(name.to_owned());
        }
        for index in matches {
            if !taken.contains(&index) {
                taken.push(index);
            }
        }
    }
    if taken.is_empty() {
        return Sections {
            text: None,
            missing,
            cut: None,
        };
    }
    let mut text = HEADER.to_owned();
    let mut parts = Vec::new();
    for index in taken {
        let (title, body) = &found[index];
        let start = text.len();
        text.push_str("\n\n## ");
        text.push_str(title);
        let mut least = text.len();
        if !body.is_empty() {
            text.push('\n');
            text.push_str(body);
            least += 2;
        }
        parts.push(Part {
            title,
            start,
            least,
        });
    }
    let cut = (text.len() > most).then(|| cut_to(&mut text, &parts, most));
    Sections {
        text: Some(text),
        missing,
        cut,
    }
}

/// Where a section stands in the text: where it starts, and the least of it worth keeping, its
/// heading and a byte of its body.
struct Part<'a> {
    title: &'a str,
    start: usize,
    least: usize,
}

/// Cuts `text` and adds the note on what did not fit, the two within `most` bytes: a section
/// goes whole, in part past its heading, or not at all.
fn cut_to(text: &mut String, parts: &[Part], most: usize) -> Cut {
    let total = text.len();
    let mut end = most;
    loop {
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        // A section that would keep none of its body goes not at all.
        if let Some(part) = parts
            .iter()
            .find(|part| part.start < end && end < part.least)
        {
            end = part.start;
        }
        let cut = cut_at(parts, end, total);
        let note = cut.note(most);
        if end + note.len() <= most || end == 0 {
            text.truncate(end);
            text.push_str(&note);
            return cut;
        }
        end = most.saturating_sub(note.len());
    }
}

/// What cutting the text at `end` leaves out of `parts`.
fn cut_at(parts: &[Part], end: usize, total: usize) -> Cut {
    let mut short = None;
    let mut left_out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let next = parts.get(index + 1).map_or(total, |next| next.start);
        if next <= end {
            continue;
        }
        if part.start < end {
            short = Some(part.title.to_owned());
        } else {
            left_out.push(part.title.to_owned());
        }
    }
    Cut {
        short,
        left_out,
        kept: end,
        dropped: total - end,
    }
}

/// The level-two sections: title and body. A heading of level one or two ends one; what stands
/// in a code fence is no heading.
fn split(handbook: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    let mut is_open = false;
    let mut fence: Option<&str> = None;
    for line in handbook.lines() {
        let start = line.trim_start();
        match fence {
            Some(mark) => {
                if start.starts_with(mark) {
                    fence = None;
                }
            }
            None => {
                fence = ["```", "~~~"]
                    .into_iter()
                    .find(|mark| start.starts_with(mark));
                if let Some(title) = line.strip_prefix("## ") {
                    let title = title.trim().trim_end_matches('#').trim();
                    sections.push((title.to_owned(), Vec::new()));
                    is_open = true;
                    continue;
                }
                if line.starts_with("# ") {
                    is_open = false;
                    continue;
                }
            }
        }
        if is_open && let Some((_, body)) = sections.last_mut() {
            body.push(line);
        }
    }
    sections
        .into_iter()
        .map(|(title, body)| (title, body.join("\n").trim().to_owned()))
        .collect()
}

/// The parts of `template`, or of the usual five when it is empty, that no heading or label of
/// the spec stands for.
pub(in crate::crew) fn missing_parts(spec: &str, template: &[String]) -> Vec<String> {
    let labels: Vec<String> = spec.lines().filter_map(label).collect();
    let has = |names: &[&str]| {
        labels
            .iter()
            .any(|label| names.iter().any(|name| stands_for(label, name)))
    };
    if template.is_empty() {
        USUAL
            .iter()
            .filter(|(_, names)| !has(names))
            .map(|(part, _)| (*part).to_owned())
            .collect()
    } else {
        template
            .iter()
            .filter(|part| !has(&[part.to_lowercase().trim()]))
            .cloned()
            .collect()
    }
}

/// The part of a line that names what follows: a heading's words, what stands before a colon,
/// or a line in bold; lowercase.
fn label(line: &str) -> Option<String> {
    let line = line.trim();
    let is_heading = line.starts_with('#');
    let words = line
        .trim_start_matches(['#', '-', '*', '>', ' '])
        .trim_start_matches(|first: char| first.is_ascii_digit())
        .trim_start_matches(['.', ')', '、', ' ', '*', '【', '[']);
    let named = match words.split_once([':', '：', '】', ']']) {
        Some((before, _)) => before,
        None if is_heading || (line.starts_with("**") && line.ends_with("**")) => words,
        None => return None,
    };
    let named = named.trim().trim_end_matches(['*', ' ']);
    (!named.is_empty()).then(|| named.to_lowercase())
}

/// Whether a label stands for `name`: it begins with it, and in languages written with spaces
/// no word goes on there.
fn stands_for(label: &str, name: &str) -> bool {
    label.strip_prefix(name).is_some_and(|rest| {
        !name.is_ascii()
            || !rest.starts_with(|next: char| next.is_ascii_alphanumeric() || next == '\'')
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const HANDBOOK: &str = "# Rules\nAlways.\n\n## Testing\nRun `just test`.\n\n### Slow ones\nAt night.\n\n\
                            ## Style\n```\n## not a heading\n```\nShort lines.\n# Other\nNot part of Style.\n";

    fn names(wanted: &[&str]) -> Vec<String> {
        wanted.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_named_sections_go_with_the_task() {
        let found = sections(HANDBOOK, &names(&["style", "## testing", "Release"]), 8192);
        assert_eq!(
            found.text.as_deref(),
            Some(
                "From the project's handbook:\n\n## Style\n```\n## not a heading\n```\nShort lines.\n\n\
                 ## Testing\nRun `just test`.\n\n### Slow ones\nAt night."
            )
        );
        assert_eq!(found.missing, ["Release"]);
        assert_eq!(found.cut, None);
        assert_eq!(sections(HANDBOOK, &[], 8192), Sections::default());
    }

    #[test]
    fn long_sections_are_cut_at_a_character() {
        let handbook = format!("## Big\n{}", "中".repeat(100));
        let found = sections(&handbook, &names(&["Big"]), 200);
        let text = found.text.unwrap();
        assert!(text.len() <= 200, "{}", text.len());
        assert!(
            text.ends_with(
                "…(the rest did not fit: “Big” was cut short; ask the pilot for what you need of it)"
            ),
            "{text}"
        );
        let cut = found.cut.unwrap();
        assert_eq!(cut.short.as_deref(), Some("Big"));
        assert!(cut.left_out.is_empty());
        assert_eq!(
            cut.kept + cut.dropped,
            "From the project's handbook:\n\n## Big\n".len() + 300
        );
        assert!(text.starts_with("From the project's handbook:\n\n## Big\n中"));
    }

    #[test]
    fn what_did_not_fit_is_named_with_its_bytes() {
        let handbook = format!(
            "## One\n{}\n## Two\n{}\n## Three\nShort.\n## Four\nShort too.",
            "a".repeat(300),
            "b".repeat(300)
        );
        let wanted = names(&["One", "Two", "Three", "Four"]);
        let whole = sections(&handbook, &wanted, 8192).text.unwrap();
        let found = sections(&handbook, &wanted, 500);
        let text = found.text.unwrap();
        assert!(text.len() <= 500, "{}", text.len());
        let cut = found.cut.unwrap();
        assert_eq!(cut.short.as_deref(), Some("Two"));
        assert_eq!(cut.left_out, ["Three", "Four"]);
        assert_eq!(cut.kept + cut.dropped, whole.len());
        assert_eq!(&text[..cut.kept], &whole[..cut.kept]);
        assert!(
            text.ends_with(
                "…(the rest did not fit: “Two” was cut short and “Three”, “Four” were left out; \
                 ask the pilot for what you need of it)"
            ),
            "{text}"
        );
        assert_eq!(
            cut.sections_said(),
            "“Two” was cut short and “Three”, “Four” were left out"
        );
    }

    #[test]
    fn a_section_that_would_keep_only_its_heading_is_left_out_whole() {
        let handbook = format!("## One\n{}\n## Two\n{}", "a".repeat(100), "b".repeat(200));
        let wanted = names(&["One", "Two"]);
        let one = "From the project's handbook:\n\n## One\n".len() + 100;
        let note =
            "\n…(the rest did not fit: “Two” was left out; ask the pilot for what you need of it)";
        // Room for "One", the note and a few bytes of "Two"'s heading, or its whole heading line
        // (the note on a section cut short is a byte longer).
        for more in [4, "\n\n## Two\n".len() + 1] {
            let found = sections(&handbook, &wanted, one + note.len() + more);
            let text = found.text.unwrap();
            assert_eq!(text, format!("{}{note}", &text[..one]));
            let cut = found.cut.unwrap();
            assert_eq!((cut.short, cut.left_out), (None, vec!["Two".to_owned()]));
            assert_eq!(cut.kept, one);
        }
    }

    #[test]
    fn a_note_that_would_crowd_out_the_sections_names_none() {
        let long = "Long ".repeat(20);
        let handbook = format!(
            "## One
{}
## {long}
More.",
            "a".repeat(300)
        );
        let wanted = names(&["One", long.trim()]);
        let found = sections(&handbook, &wanted, 200);
        let text = found.text.unwrap();
        assert!(text.len() <= 200, "{}", text.len());
        assert!(
            text.ends_with("…(the rest did not fit; ask the pilot for what you need of it)"),
            "{text}"
        );
        // The pilot still hears them all.
        let cut = found.cut.unwrap();
        assert_eq!(cut.short.as_deref(), Some("One"));
        assert_eq!(cut.left_out, [long.trim()]);
    }

    #[test]
    fn a_spec_with_the_usual_parts_misses_nothing() {
        let spec = "## Why\nUsers ask.\n**What to do**\n1. It.\nVerify: run the tests\n\
                    - Don't touch: the API\n## Hand in\nA branch.";
        assert!(
            missing_parts(spec, &[]).is_empty(),
            "{:?}",
            missing_parts(spec, &[])
        );
        let spec = "背景：用户要\n要做的事：修好\n怎么验证：跑测试\n## 别动\n接口\n【交件】分支";
        assert!(
            missing_parts(spec, &[]).is_empty(),
            "{:?}",
            missing_parts(spec, &[])
        );
    }

    #[test]
    fn what_is_missing_is_named() {
        let spec = "Do it all.\n## Don't touch\nThe API.";
        assert_eq!(
            missing_parts(spec, &[]),
            ["why", "do", "verify", "hand in"],
            "a heading that says don't touch is no part named do"
        );
        let template = names(&["Repro", "Expected"]);
        assert_eq!(missing_parts("Repro: open it", &template), ["Expected"]);
        assert!(missing_parts("# Repro steps\n# Expected result", &template).is_empty());
    }
}
