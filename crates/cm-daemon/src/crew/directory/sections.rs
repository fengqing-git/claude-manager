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
const CUT: &str = "\n…(the rest did not fit)";

/// The `##` sections of `handbook` that `wanted` names, at most `most` bytes of them, and the
/// names it has no section for.
pub(in crate::crew) fn sections(
    handbook: &str,
    wanted: &[String],
    most: usize,
) -> (Option<String>, Vec<String>) {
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
        return (None, missing);
    }
    let mut text = HEADER.to_owned();
    for index in taken {
        let (title, body) = &found[index];
        text.push_str("\n\n## ");
        text.push_str(title);
        if !body.is_empty() {
            text.push('\n');
            text.push_str(body);
        }
    }
    if text.len() > most {
        let mut end = most.saturating_sub(CUT.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(CUT);
    }
    (Some(text), missing)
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
        let (text, missing) = sections(HANDBOOK, &names(&["style", "## testing", "Release"]), 8192);
        assert_eq!(
            text.as_deref(),
            Some(
                "From the project's handbook:\n\n## Style\n```\n## not a heading\n```\nShort lines.\n\n\
                 ## Testing\nRun `just test`.\n\n### Slow ones\nAt night."
            )
        );
        assert_eq!(missing, ["Release"]);
        assert_eq!(sections(HANDBOOK, &[], 8192), (None, Vec::new()));
    }

    #[test]
    fn long_sections_are_cut_at_a_character() {
        let handbook = format!("## Big\n{}", "中".repeat(100));
        let (text, _) = sections(&handbook, &names(&["Big"]), 100);
        let text = text.unwrap();
        assert!(text.len() <= 100, "{}", text.len());
        assert!(text.ends_with("…(the rest did not fit)"), "{text}");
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
