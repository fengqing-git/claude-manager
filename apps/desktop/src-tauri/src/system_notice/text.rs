//! The words of each notification in every interface language. The daemon sends the figures
//! and program names; anything missing or malformed is left out rather than shown wrong.

use std::collections::BTreeMap;

use cm_model::Language;

use super::SystemNote;

/// This Mac's open files: one notification at a time, the latest in place of an earlier one.
pub(super) const OPEN_FILES_ID: &str = "open-files-low";
/// A failed collaboration task: one notification per task, followed by its id.
#[cfg(any(target_os = "macos", test))]
pub(super) const TASK_FAILED_PREFIX: &str = "task-failed-";
/// Program names the notification lists.
const NAMED: usize = 3;
/// Longer names are cut; the kernel keeps 32 bytes anyway.
const NAME_CHARS: usize = 40;
/// The window's headline for a failed task, which names it, cut to fit a banner.
#[cfg(any(target_os = "macos", test))]
const HEADLINE_CHARS: usize = 120;

/// A collaboration task failed while the app had no Dock icon to bounce. `headline` is the
/// window's own reminder, already in the interface language; clicking opens 「協作」.
#[cfg(any(target_os = "macos", test))]
pub(super) fn task_failed(task: &str, headline: &str, language: Language) -> SystemNote {
    let body = match language {
        Language::ZhTw => "按一下前往「協作」查看原因。",
        Language::ZhCn => "点按前往“协作”查看原因。",
        Language::Ja => "クリックすると「コラボレーション」で原因を確認できます。",
        Language::En => "Click to see why in Collaboration.",
    };
    SystemNote {
        id: format!("{TASK_FAILED_PREFIX}{task}"),
        title: headline
            .chars()
            .filter(|char| !char.is_control())
            .take(HEADLINE_CHARS)
            .collect(),
        body: body.to_owned(),
    }
}

/// This Mac has almost used up the files it can have open at once (`open_files_low`).
pub(super) fn open_files_low(params: &BTreeMap<String, String>, language: Language) -> SystemNote {
    let number = |key: &str| params.get(key).and_then(|value| value.parse::<u64>().ok());
    let programs: Vec<String> = params
        .get("programs")
        .map(|names| {
            names
                .lines()
                .map(clean)
                .filter(|name| !name.is_empty())
                .take(NAMED)
                .collect()
        })
        .unwrap_or_default();
    let usage = match (number("percent"), number("open"), number("limit")) {
        (Some(percent), Some(open), Some(limit)) => Some((percent, grouped(open), grouped(limit))),
        _ => None,
    };
    let resume = number("resumeBelow");
    let (title, sentences) = match language {
        Language::ZhTw => (
            "這台 Mac 開啟的檔案快到上限了",
            [
                usage.map(|(percent, open, limit)| format!("已用 {percent}%（{open}／{limit}）。")),
                list(&programs, "、", "、")
                    .map(|names| format!("開最多檔案的是 {names}。")),
                Some(match resume {
                    Some(resume) => format!(
                        "Claude Manager 暫時不在這台 Mac 啟動新的派工 agent，降到 {resume}% 以下會自動繼續。"
                    ),
                    None => "Claude Manager 暫時不在這台 Mac 啟動新的派工 agent，降下來後會自動繼續。"
                        .to_owned(),
                }),
                Some("建議先停掉幾個派工任務。".to_owned()),
            ],
        ),
        Language::ZhCn => (
            "这台 Mac 打开的文件快到上限了",
            [
                usage.map(|(percent, open, limit)| format!("已用 {percent}%（{open}/{limit}）。")),
                list(&programs, "、", "、")
                    .map(|names| format!("打开文件最多的是 {names}。")),
                Some(match resume {
                    Some(resume) => format!(
                        "Claude Manager 暂时不在这台 Mac 上启动新的派工 agent，降到 {resume}% 以下会自动继续。"
                    ),
                    None => "Claude Manager 暂时不在这台 Mac 上启动新的派工 agent，降下来后会自动继续。"
                        .to_owned(),
                }),
                Some("建议先停掉几个派工任务。".to_owned()),
            ],
        ),
        Language::Ja => (
            "この Mac で開いているファイルが上限に近づいています",
            [
                usage.map(|(percent, open, limit)| format!("{percent}% を使用中（{open}／{limit}）。")),
                list(&programs, "、", "、")
                    .map(|names| format!("ファイルを多く開いているのは {names} です。")),
                Some(match resume {
                    Some(resume) => format!(
                        "{resume}% を下回るまで、Claude Manager はこの Mac で agent の新しいタスクを開始しません（下回ると自動で再開します）。"
                    ),
                    None => "開いているファイルが減るまで、Claude Manager はこの Mac で agent の新しいタスクを開始しません（減ると自動で再開します）。"
                        .to_owned(),
                }),
                Some("いくつかのタスクを止めることをおすすめします。".to_owned()),
            ],
        ),
        Language::En => (
            "This Mac is close to its limit of open files",
            [
                usage.map(|(percent, open, limit)| format!("{percent}% in use ({open} of {limit}).")),
                list(&programs, ", ", " and ")
                    .map(|names| format!("Programs with the most open: {names}.")),
                Some(match resume {
                    Some(resume) => format!(
                        "Claude Manager won’t start new agent tasks on this Mac until fewer than {resume}% are in use, then carries on by itself."
                    ),
                    None => "Claude Manager won’t start new agent tasks on this Mac until fewer files are open, then carries on by itself."
                        .to_owned(),
                }),
                Some("Consider stopping a few tasks.".to_owned()),
            ],
        ),
    };
    let separator = if language == Language::En { " " } else { "" };
    SystemNote {
        id: OPEN_FILES_ID.to_owned(),
        title: title.to_owned(),
        body: sentences
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(separator),
    }
}

/// `a, b and c`; `None` for no names.
fn list(names: &[String], between: &str, last: &str) -> Option<String> {
    match names {
        [] => None,
        [only] => Some(only.clone()),
        [rest @ .., final_name] => Some(format!("{}{last}{final_name}", rest.join(between))),
    }
}

/// `122,880`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn clean(name: &str) -> String {
    name.chars()
        .filter(|char| !char.is_control())
        .take(NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn full() -> BTreeMap<String, String> {
        params(&[
            ("percent", "87"),
            ("open", "106903"),
            ("limit", "122880"),
            ("resumeBelow", "80"),
            ("programs", "codex\nnode\nGoogle Chrome"),
        ])
    }

    #[test]
    fn a_failed_task_keeps_a_notification_of_its_own_with_the_window_headline() {
        let note = task_failed("t7k2", "「部署\n腳本」失敗了", Language::ZhTw);
        assert_eq!(note.id, "task-failed-t7k2");
        assert_eq!(note.title, "「部署腳本」失敗了");
        assert_eq!(note.body, "按一下前往「協作」查看原因。");
        let long = "x".repeat(500);
        let note = task_failed("t7k2", &long, Language::En);
        assert_eq!(note.title.chars().count(), HEADLINE_CHARS);
        assert_eq!(note.body, "Click to see why in Collaboration.");
    }

    #[test]
    fn says_how_full_who_holds_the_most_and_what_happens_next_in_every_language() {
        let note = open_files_low(&full(), Language::ZhTw);
        assert_eq!(note.title, "這台 Mac 開啟的檔案快到上限了");
        assert_eq!(
            note.body,
            "已用 87%（106,903／122,880）。開最多檔案的是 codex、node、Google Chrome。\
             Claude Manager 暫時不在這台 Mac 啟動新的派工 agent，降到 80% 以下會自動繼續。\
             建議先停掉幾個派工任務。"
        );
        let note = open_files_low(&full(), Language::ZhCn);
        assert_eq!(note.title, "这台 Mac 打开的文件快到上限了");
        assert_eq!(
            note.body,
            "已用 87%（106,903/122,880）。打开文件最多的是 codex、node、Google Chrome。\
             Claude Manager 暂时不在这台 Mac 上启动新的派工 agent，降到 80% 以下会自动继续。\
             建议先停掉几个派工任务。"
        );
        let note = open_files_low(&full(), Language::Ja);
        assert_eq!(
            note.title,
            "この Mac で開いているファイルが上限に近づいています"
        );
        assert_eq!(
            note.body,
            "87% を使用中（106,903／122,880）。ファイルを多く開いているのは codex、node、Google Chrome です。\
             80% を下回るまで、Claude Manager はこの Mac で agent の新しいタスクを開始しません（下回ると自動で再開します）。\
             いくつかのタスクを止めることをおすすめします。"
        );
        let note = open_files_low(&full(), Language::En);
        assert_eq!(note.title, "This Mac is close to its limit of open files");
        assert_eq!(
            note.body,
            "87% in use (106,903 of 122,880). Programs with the most open: codex, node and Google \
             Chrome. Claude Manager won’t start new agent tasks on this Mac until fewer than 80% \
             are in use, then carries on by itself. Consider stopping a few tasks."
        );
        assert_eq!(note.id, OPEN_FILES_ID);
    }

    #[test]
    fn leaves_out_what_did_not_come() {
        let note = open_files_low(
            &params(&[("percent", "x"), ("programs", "\n\n")]),
            Language::En,
        );
        assert_eq!(
            note.body,
            "Claude Manager won’t start new agent tasks on this Mac until fewer files are open, \
             then carries on by itself. Consider stopping a few tasks."
        );
        let note = open_files_low(&params(&[("programs", "codex")]), Language::ZhTw);
        assert!(
            note.body.starts_with("開最多檔案的是 codex。"),
            "{}",
            note.body
        );
    }

    #[test]
    fn names_at_most_three_programs_cut_short_and_without_control_characters() {
        let long = "x".repeat(80);
        let names = format!("a\u{7}b\nc\n{long}\nd");
        let note = open_files_low(&params(&[("programs", &names)]), Language::En);
        assert!(
            note.body.starts_with(&format!(
                "Programs with the most open: ab, c and {}.",
                "x".repeat(NAME_CHARS)
            )),
            "{}",
            note.body
        );
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(122_880), "122,880");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
