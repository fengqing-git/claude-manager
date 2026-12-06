//! The words the computer puts in a title, in the language a phone said it uses: 「貼上的內容」
//! and 「這臺電腦」, as the app's own strings word them.

use cm_remote::api::list_rules::TitleWords;

/// The languages the app speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Language {
    Traditional,
    Simplified,
    Japanese,
    English,
}

impl Language {
    /// From a BCP 47 tag; English for one the app does not speak, or none.
    pub(crate) fn of(tag: Option<&str>) -> Self {
        let tag = tag.unwrap_or_default().to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        match parts.next() {
            Some("zh") => {
                if parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) {
                    Self::Traditional
                } else {
                    Self::Simplified
                }
            }
            Some("ja") => Self::Japanese,
            _ => Self::English,
        }
    }

    pub(crate) fn words(self) -> TitleWords<'static> {
        let (pasted, this_computer) = match self {
            Self::Traditional => ("貼上的內容", "這臺電腦"),
            Self::Simplified => ("粘贴的内容", "这台电脑"),
            Self::Japanese => ("貼り付けた内容", "このコンピュータ"),
            Self::English => ("Pasted content", "This computer"),
        };
        TitleWords {
            pasted,
            this_computer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::api::machine::this_computer;

    #[test]
    fn says_this_computer_as_the_folder_list_does() {
        for tag in [
            Some("zh-Hant-TW"),
            Some("zh-CN"),
            Some("ja-JP"),
            Some("fr"),
            None,
        ] {
            assert_eq!(Language::of(tag).words().this_computer, this_computer(tag));
        }
        assert_eq!(Language::of(Some("zh-TW")).words().pasted, "貼上的內容");
    }
}
