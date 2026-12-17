//! The words of a linked window's own dialogs.

use cm_model::Language;

pub(super) struct OpenAddress {
    pub(super) title: &'static str,
    pub(super) message: String,
    pub(super) open: &'static str,
    pub(super) cancel: &'static str,
}

/// Asks whether `url`, which came from `whose` computer and leads to `host`, may open here.
pub(super) fn open_address(language: Language, whose: &str, host: &str, url: &str) -> OpenAddress {
    let (title, message, open, cancel) = match language {
        Language::ZhTw => (
            "在這台電腦的瀏覽器開啟？",
            format!("這個網址來自「{whose}」的電腦，會連到 {host}：\n\n{url}"),
            "開啟",
            "取消",
        ),
        Language::ZhCn => (
            "在这台电脑的浏览器打开？",
            format!("这个网址来自“{whose}”的电脑，会连到 {host}：\n\n{url}"),
            "打开",
            "取消",
        ),
        Language::En => (
            "Open in this computer's browser?",
            format!(
                "This address comes from the computer of “{whose}” and leads to {host}:\n\n{url}"
            ),
            "Open",
            "Cancel",
        ),
        Language::Ja => (
            "このコンピュータのブラウザで開きますか？",
            format!(
                "このアドレスは「{whose}」のコンピュータからのもので、{host} につながります：\n\n{url}"
            ),
            "開く",
            "キャンセル",
        ),
    };
    OpenAddress {
        title,
        message,
        open,
        cancel,
    }
}

pub(super) struct OwnAddress {
    pub(super) title: &'static str,
    pub(super) message: String,
    pub(super) close: &'static str,
}

/// Says why `url`, which stands for `whose` computer itself, does not open here.
pub(super) fn own_address(language: Language, whose: &str, url: &str) -> OwnAddress {
    let (title, message, close) = match language {
        Language::ZhTw => (
            "這個網址要在那台電腦上開啟",
            format!("它指的是「{whose}」的電腦本身，在這裡開啟會連到你自己的電腦：\n\n{url}"),
            "好",
        ),
        Language::ZhCn => (
            "这个网址要在那台电脑上打开",
            format!("它指的是“{whose}”的电脑本身，在这里打开会连到你自己的电脑：\n\n{url}"),
            "好",
        ),
        Language::En => (
            "Open this address on that computer",
            format!(
                "It stands for the computer of “{whose}” itself. Opened here, it would lead to \
                 your own:\n\n{url}"
            ),
            "OK",
        ),
        Language::Ja => (
            "このアドレスは相手のコンピュータで開いてください",
            format!(
                "「{whose}」のコンピュータ自身を指しています。ここで開くと、お使いのコンピュータ\
                 につながります：\n\n{url}"
            ),
            "OK",
        ),
    };
    OwnAddress {
        title,
        message,
        close,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGUAGES: [Language; 4] = [Language::ZhTw, Language::ZhCn, Language::En, Language::Ja];

    #[test]
    fn every_language_names_the_computer_and_the_address() {
        let url = "https://example.com/?next=https%3A%2F%2Felsewhere.example";
        for language in LANGUAGES {
            let words = open_address(language, "Ada", "example.com", url);
            let (before, after) = words.message.split_once("\n\n").unwrap();
            assert!(before.contains("Ada") && before.contains("example.com"));
            assert_eq!(after, url);
            assert!(words.open != words.cancel);
            let words = own_address(language, "Ada", url);
            assert!(words.message.contains("Ada") && words.message.ends_with(url));
            assert!(!words.message.contains("  "), "{}", words.message);
        }
    }
}
