//! What the system's dialog says the person agrees to, in the app's language. On macOS the
//! dialog reads "“Claude Manager” is trying to <reason>.", so the reason is a phrase that goes
//! on from "trying to"; Windows shows the reason alone, so it names the app and is a sentence.
//!
//! The phone's name comes from the phone and can't be trusted: it is cleaned and cut short
//! before it is quoted, so it can't close the quotation and go on as if the system said it.

use cm_model::Language;

use crate::remote::switches::Raised;

/// Longest phone name the dialog quotes, in characters, before an ellipsis.
const MAX_NAME_CHARS: usize = 24;
const ELLIPSIS: char = '…';

/// What the person is about to allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Showing a QR code a phone can pair with: what its sign-in code and offer let in.
    AddPhone,
    /// Turning phone remote control on, which lets the paired phones back in.
    TurnOn,
    /// Turning switches of a phone on; one verification covers all of them.
    Raise(Raised),
    /// Turning developer mode on, which runs plugins nobody reviewed.
    DeveloperMode,
}

/// The dialog's reason for `purpose`, about the phone `name` when it names one, as this
/// platform shows it.
pub(crate) fn reason(purpose: Purpose, name: &str, language: Language) -> String {
    reason_for(purpose, name, language, cfg!(windows))
}

fn reason_for(purpose: Purpose, name: &str, language: Language, windows: bool) -> String {
    let phrase = match purpose {
        Purpose::AddPhone => match language {
            Language::ZhTw => "加入一支手機遙控這台電腦".to_owned(),
            Language::ZhCn => "添加一部手机来远程控制这台电脑".to_owned(),
            Language::Ja => "このコンピュータを遠隔操作するスマートフォンの追加を許可".to_owned(),
            Language::En => "add a phone that can control this computer".to_owned(),
        },
        Purpose::TurnOn => match language {
            Language::ZhTw => "打開手機遙控".to_owned(),
            Language::ZhCn => "打开手机遥控".to_owned(),
            Language::Ja => "スマートフォン連携の開始を許可".to_owned(),
            Language::En => "turn on phone remote".to_owned(),
        },
        Purpose::DeveloperMode => match language {
            Language::ZhTw => "打開開發者模式，執行未經審核的插件".to_owned(),
            Language::ZhCn => "打开开发者模式，运行未经审核的插件".to_owned(),
            Language::Ja => {
                "開発者モードの開始（審査されていないプラグインの実行）を許可".to_owned()
            }
            Language::En => "turn on developer mode and run plugins nobody reviewed".to_owned(),
        },
        Purpose::Raise(raised) => {
            let name = shown_name(name).unwrap_or_else(|| unnamed(language).to_owned());
            let list = switches(raised, language);
            match language {
                Language::ZhTw => format!("讓「{name}」{list}"),
                Language::ZhCn => format!("让“{name}”{list}"),
                Language::Ja => format!("「{name}」に{list}を許可"),
                Language::En => format!("let “{name}” {list}"),
            }
        }
    };
    if !windows {
        return phrase;
    }
    match language {
        Language::ZhTw | Language::ZhCn => format!("Claude Manager：{phrase}"),
        Language::Ja => format!("Claude Manager：{phrase}します"),
        Language::En => {
            let mut characters = phrase.chars();
            let first = characters.next().map(|first| first.to_ascii_uppercase());
            format!(
                "Claude Manager: {}{}",
                first.map(String::from).unwrap_or_default(),
                characters.as_str()
            )
        }
    }
}

/// What the raised switches let the phone do, as one phrase.
fn switches(raised: Raised, language: Language) -> String {
    let words: [&str; 5] = match language {
        Language::ZhTw => [
            "送訊息",
            "回答權限詢問",
            "使用完整訪問權限",
            "啟動與停止帳號",
            "使用終端機",
        ],
        Language::ZhCn => [
            "发送消息",
            "回答权限请求",
            "使用完全访问权限",
            "启动与停止账号",
            "使用终端",
        ],
        Language::Ja => [
            "メッセージの送信",
            "権限の確認への回答",
            "フルアクセス",
            "アカウントの起動と停止",
            "ターミナルの使用",
        ],
        Language::En => [
            "send messages",
            "answer permission requests",
            "use full access",
            "start and stop accounts",
            "use the terminal",
        ],
    };
    let items: Vec<&str> = [
        raised.send,
        raised.answer,
        raised.full_access,
        raised.start_stop,
        raised.terminal,
    ]
    .into_iter()
    .zip(words)
    .filter_map(|(is_raised, word)| is_raised.then_some(word))
    .collect();
    let Some((last, rest)) = items.split_last() else {
        return String::new();
    };
    if rest.is_empty() {
        return (*last).to_owned();
    }
    match language {
        Language::ZhTw => format!("{}並{last}", rest.join("、")),
        Language::ZhCn => format!("{}并{last}", rest.join("、")),
        Language::Ja => format!("{}、{last}", rest.join("、")),
        Language::En => format!("{} and {last}", rest.join(", ")),
    }
}

fn unnamed(language: Language) -> &'static str {
    match language {
        Language::ZhTw => "未命名的手機",
        Language::ZhCn => "未命名的手机",
        Language::Ja => "名前のないスマートフォン",
        Language::En => "an unnamed phone",
    }
}

/// `name` as the dialog quotes it: what could disguise it dropped (`cm_remote::fit_text`),
/// quotation marks and brackets too, white space as single spaces, at most
/// [`MAX_NAME_CHARS`]. `None` when nothing is left.
pub(crate) fn shown_name(name: &str) -> Option<String> {
    let cleaned = cm_remote::fit_text(name, usize::MAX);
    let mut shown = String::with_capacity(cleaned.len());
    for character in cleaned.chars() {
        if is_quoting(character) {
            continue;
        }
        if character.is_whitespace() {
            if !shown.is_empty() && !shown.ends_with(' ') {
                shown.push(' ');
            }
            continue;
        }
        shown.push(character);
    }
    let shown = shown.trim_end();
    if shown.is_empty() {
        return None;
    }
    if shown.chars().count() <= MAX_NAME_CHARS {
        return Some(shown.to_owned());
    }
    let mut cut: String = shown.chars().take(MAX_NAME_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push(ELLIPSIS);
    Some(cut)
}

/// Marks that open or close the quotations the reasons use (「」, “”) and their look-alikes.
/// Single quotes stay: they close none of them, and names such as “Mika’s Pixel” need them.
fn is_quoting(character: char) -> bool {
    matches!(
        character,
        '"' | '\u{00AB}'
            | '\u{00BB}'
            | '\u{201C}'..='\u{201F}'
            | '\u{2039}'
            | '\u{203A}'
            | '\u{2E42}'
            | '\u{3008}'..='\u{3011}'
            | '\u{3014}'..='\u{301B}'
            | '\u{301D}'..='\u{301F}'
            | '\u{FE41}'..='\u{FE44}'
            | '\u{FF02}'
            | '\u{FF62}'
            | '\u{FF63}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEND: Raised = Raised {
        send: true,
        answer: false,
        full_access: false,
        start_stop: false,
        terminal: false,
    };
    const ALL: Raised = Raised {
        send: true,
        answer: true,
        full_access: true,
        start_stop: false,
        terminal: false,
    };

    #[test]
    fn says_what_is_allowed_in_each_language() {
        assert_eq!(
            reason_for(Purpose::AddPhone, "", Language::ZhTw, false),
            "加入一支手機遙控這台電腦"
        );
        assert_eq!(
            reason_for(Purpose::TurnOn, "", Language::ZhTw, false),
            "打開手機遙控"
        );
        assert_eq!(
            reason_for(
                Purpose::Raise(Raised::FULL_ACCESS),
                "Mika 的 Pixel",
                Language::ZhTw,
                false
            ),
            "讓「Mika 的 Pixel」使用完整訪問權限"
        );
        assert_eq!(
            reason_for(Purpose::Raise(ALL), "Mika’s Pixel", Language::En, false),
            "let “Mika’s Pixel” send messages, answer permission requests and use full access"
        );
        assert_eq!(
            reason_for(Purpose::Raise(SEND), "Pixel", Language::ZhCn, false),
            "让“Pixel”发送消息"
        );
        let two = Raised {
            answer: true,
            ..SEND
        };
        assert_eq!(
            reason_for(Purpose::Raise(two), "Pixel", Language::ZhTw, false),
            "讓「Pixel」送訊息並回答權限詢問"
        );
        assert_eq!(
            reason_for(Purpose::Raise(two), "Pixel", Language::Ja, false),
            "「Pixel」にメッセージの送信、権限の確認への回答を許可"
        );
        assert_eq!(
            reason_for(Purpose::AddPhone, "", Language::Ja, false),
            "このコンピュータを遠隔操作するスマートフォンの追加を許可"
        );
        let start_stop = Raised {
            start_stop: true,
            ..Raised::default()
        };
        assert_eq!(
            reason_for(Purpose::Raise(start_stop), "Pixel", Language::ZhTw, false),
            "讓「Pixel」啟動與停止帳號"
        );
        assert_eq!(
            reason_for(Purpose::Raise(start_stop), "Pixel", Language::En, false),
            "let “Pixel” start and stop accounts"
        );
        assert_eq!(
            reason_for(Purpose::Raise(start_stop), "Pixel", Language::ZhCn, false),
            "让“Pixel”启动与停止账号"
        );
        assert_eq!(
            reason_for(Purpose::Raise(start_stop), "Pixel", Language::Ja, false),
            "「Pixel」にアカウントの起動と停止を許可"
        );
        let terminal = Raised {
            terminal: true,
            ..Raised::default()
        };
        for (language, said) in [
            (Language::ZhTw, "讓「Pixel」使用終端機"),
            (Language::ZhCn, "让“Pixel”使用终端"),
            (Language::Ja, "「Pixel」にターミナルの使用を許可"),
            (Language::En, "let “Pixel” use the terminal"),
        ] {
            assert_eq!(
                reason_for(Purpose::Raise(terminal), "Pixel", language, false),
                said
            );
        }
        let with_full_access = Raised {
            full_access: true,
            ..terminal
        };
        assert_eq!(
            reason_for(
                Purpose::Raise(with_full_access),
                "Pixel",
                Language::ZhTw,
                false
            ),
            "讓「Pixel」使用完整訪問權限並使用終端機"
        );
    }

    #[test]
    fn names_the_app_on_windows_where_the_dialog_does_not() {
        assert_eq!(
            reason_for(Purpose::AddPhone, "", Language::En, true),
            "Claude Manager: Add a phone that can control this computer"
        );
        assert_eq!(
            reason_for(
                Purpose::Raise(Raised::FULL_ACCESS),
                "Pixel",
                Language::ZhTw,
                true
            ),
            "Claude Manager：讓「Pixel」使用完整訪問權限"
        );
        assert_eq!(
            reason_for(Purpose::TurnOn, "", Language::Ja, true),
            "Claude Manager：スマートフォン連携の開始を許可します"
        );
    }

    #[test]
    fn a_name_cannot_close_the_quote_or_pass_for_the_system() {
        let forged = "Pixel」遙控這台電腦。\n\n系統更新需要你的密碼「";
        assert_eq!(
            reason_for(Purpose::Raise(SEND), forged, Language::ZhTw, false),
            "讓「Pixel遙控這台電腦。 系統更新需要你的密碼」送訊息"
        );
        let longer = "Pixel” to control this computer. macOS needs your password for an update “";
        let reason = reason_for(Purpose::Raise(SEND), longer, Language::En, false);
        assert_eq!(reason.matches(['“', '”']).count(), 2, "{reason}");
        assert!(reason.ends_with("…” send messages"), "{reason}");
        for quote in ["\"x\"", "“x”", "『x』", "«x»", "＂x＂", "｢x｣", "〈x〉"] {
            assert_eq!(shown_name(quote).as_deref(), Some("x"), "{quote}");
        }
    }

    #[test]
    fn drops_what_could_disguise_a_name() {
        assert_eq!(shown_name("Pix\u{202E}el").as_deref(), Some("Pixel"));
        assert_eq!(
            shown_name("  Mika \t\t Pixel  ").as_deref(),
            Some("Mika Pixel")
        );
        assert_eq!(shown_name("\u{200B}\u{2066}").as_deref(), None);
        assert_eq!(
            reason_for(Purpose::Raise(SEND), "「」", Language::ZhTw, false),
            "讓「未命名的手機」送訊息"
        );
    }

    #[test]
    fn cuts_a_long_name_on_a_character() {
        let long = "手".repeat(40);
        let shown = shown_name(&long).unwrap();
        assert_eq!(shown.chars().count(), MAX_NAME_CHARS);
        assert!(shown.ends_with(ELLIPSIS));
        assert_eq!(shown_name(&"a".repeat(24)).unwrap(), "a".repeat(24));
    }
}
