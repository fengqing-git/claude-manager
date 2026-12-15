//! The language messages are written in: Chinese (Traditional or Simplified) or English, from
//! the system's language; English for every other language.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    ZhTw,
    ZhCn,
}

impl Lang {
    /// From a BCP 47 tag such as `zh-Hant-TW`, `zh_CN.UTF-8` or `en-US`.
    pub fn from_tag(tag: &str) -> Self {
        let tag = tag.split(['.', '@']).next().unwrap_or_default();
        let parts: Vec<String> = tag.split(['-', '_']).map(str::to_ascii_lowercase).collect();
        if parts.first().map(String::as_str) != Some("zh") {
            return Self::En;
        }
        let rest = &parts[1..];
        if rest.iter().any(|part| part == "hant") {
            return Self::ZhTw;
        }
        if rest.iter().any(|part| part == "hans") {
            return Self::ZhCn;
        }
        if rest
            .iter()
            .any(|part| matches!(part.as_str(), "tw" | "hk" | "mo"))
        {
            Self::ZhTw
        } else {
            Self::ZhCn
        }
    }

    /// The language of the system, the first one it prefers that cm-plugin speaks.
    pub fn system() -> Self {
        for tag in sys_locale::get_locales() {
            let lang = Self::from_tag(&tag);
            if lang != Self::En || tag.to_ascii_lowercase().starts_with("en") {
                return lang;
            }
        }
        Self::En
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhTw => "zh-TW",
            Self::ZhCn => "zh-CN",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        for (tag, lang) in [
            ("zh-TW", Lang::ZhTw),
            ("zh-Hant-HK", Lang::ZhTw),
            ("zh_HK.UTF-8", Lang::ZhTw),
            ("zh-CN", Lang::ZhCn),
            ("zh-Hans-TW", Lang::ZhCn),
            ("zh_SG", Lang::ZhCn),
            ("zh", Lang::ZhCn),
            ("en-US", Lang::En),
            ("ja-JP", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(Lang::from_tag(tag), lang, "{tag}");
        }
    }
}
