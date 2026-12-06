//! The title a conversation goes by (`chooseTitle` of `conversationLabel.ts`, and the row titles
//! of the computer's sidebar).

use super::super::read::ListTitleFrom;
use super::paths::base_name;

/// What a conversation could be called. Each is absent rather than empty, as the computer reads
/// it, except the first message, which counts even when empty.
#[derive(Debug, Clone, Copy, Default)]
pub struct TitleSources<'a> {
    /// The person's own, given on the computer or a phone.
    pub custom: Option<&'a str>,
    /// Claude Code's, and whether it was given with `/rename`.
    pub claude: Option<(&'a str, bool)>,
    /// The one it was started with as a sub-session.
    pub given: Option<&'a str>,
    /// Its first message, without pasted content.
    pub said: Option<&'a str>,
    /// Its first message was nothing but pasted text.
    pub was_pasted: bool,
}

/// The best name it has, and where it came from: the person's own, one Claude Code was given,
/// the one it was started with, the one Claude Code made up, its first message, and `pasted`'s
/// words. None leaves it to where it works.
pub fn choose_title<'a>(
    sources: &TitleSources<'a>,
    pasted: &'a str,
) -> Option<(&'a str, ListTitleFrom)> {
    if let Some(custom) = sources.custom {
        return Some((custom, ListTitleFrom::Custom));
    }
    if let Some((title, true)) = sources.claude {
        return Some((title, ListTitleFrom::Claude));
    }
    if let Some(given) = sources.given {
        return Some((given, ListTitleFrom::Given));
    }
    if let Some((title, _)) = sources.claude {
        return Some((title, ListTitleFrom::Claude));
    }
    if let Some(said) = sources.said {
        return Some((said, ListTitleFrom::Said));
    }
    sources
        .was_pasted
        .then_some((pasted, ListTitleFrom::Pasted))
}

/// Where a conversation works, which names it while nothing else does.
#[derive(Debug, Clone, Copy)]
pub enum TitlePlace<'a> {
    /// Its worktree, by name.
    Worktree(&'a str),
    /// The account's own folder.
    ThisComputer,
    /// Its project's folder, by path.
    Folder(&'a str),
}

/// The words a title may need, in the language of whoever reads it.
#[derive(Debug, Clone, Copy)]
pub struct TitleWords<'a> {
    /// 「貼上的內容」.
    pub pasted: &'a str,
    /// 「這臺電腦」.
    pub this_computer: &'a str,
}

/// A row's title as the computer's sidebar shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTitle {
    pub title: String,
    pub from: ListTitleFrom,
    /// The person gave the title.
    pub is_custom: bool,
    /// What it goes by without the person's title.
    pub automatic: String,
}

pub fn row_title(
    sources: &TitleSources<'_>,
    place: TitlePlace<'_>,
    words: TitleWords<'_>,
) -> RowTitle {
    let (place, place_from) = match place {
        TitlePlace::Worktree(name) => (name.to_owned(), ListTitleFrom::Place),
        TitlePlace::ThisComputer => (words.this_computer.to_owned(), ListTitleFrom::ThisComputer),
        TitlePlace::Folder(path) => (base_name(path), ListTitleFrom::Place),
    };
    let (title, from) = match choose_title(sources, words.pasted) {
        Some((title, from)) => (title.to_owned(), from),
        None => (place.clone(), place_from),
    };
    let automatic = TitleSources {
        custom: None,
        ..*sources
    };
    let automatic = match choose_title(&automatic, words.pasted) {
        Some((title, _)) => title.to_owned(),
        None => place,
    };
    RowTitle {
        title,
        from,
        is_custom: sources.custom.is_some(),
        automatic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: TitleWords<'static> = TitleWords {
        pasted: "Pasted content",
        this_computer: "This computer",
    };

    #[test]
    fn the_persons_own_comes_first_then_a_rename_then_the_given_one() {
        let mut sources = TitleSources {
            custom: Some("Mine"),
            claude: Some(("Renamed", true)),
            given: Some("Given"),
            said: Some("fix it"),
            was_pasted: false,
        };
        let place = TitlePlace::Folder("/Users/me/app");
        let first = row_title(&sources, place, WORDS);
        assert_eq!(
            (first.title.as_str(), first.from, first.is_custom),
            ("Mine", ListTitleFrom::Custom, true)
        );
        assert_eq!(first.automatic, "Renamed");
        sources.custom = None;
        assert_eq!(row_title(&sources, place, WORDS).title, "Renamed");
        sources.claude = Some(("Made up", false));
        assert_eq!(row_title(&sources, place, WORDS).title, "Given");
        sources.given = None;
        assert_eq!(row_title(&sources, place, WORDS).title, "Made up");
        sources.claude = None;
        assert_eq!(row_title(&sources, place, WORDS).from, ListTitleFrom::Said);
    }

    #[test]
    fn a_paste_then_the_place_name_it_last() {
        let pasted = TitleSources {
            was_pasted: true,
            ..TitleSources::default()
        };
        let place = TitlePlace::Worktree("fix-login");
        let title = row_title(&pasted, place, WORDS);
        assert_eq!(
            (title.title.as_str(), title.from),
            ("Pasted content", ListTitleFrom::Pasted)
        );
        let nothing = TitleSources::default();
        let title = row_title(&nothing, place, WORDS);
        assert_eq!(
            (title.title.as_str(), title.from),
            ("fix-login", ListTitleFrom::Place)
        );
        let title = row_title(&nothing, TitlePlace::ThisComputer, WORDS);
        assert_eq!(title.from, ListTitleFrom::ThisComputer);
        assert_eq!(
            row_title(&nothing, TitlePlace::Folder("/a/app/"), WORDS).title,
            "app"
        );
    }
}
