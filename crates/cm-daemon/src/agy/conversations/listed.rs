//! A conversation as agy lists it, as the app's list has it.

use cm_chat::agy::as_sent;
use cm_conversations::{MAX_CWD, MAX_TITLE, one_line, prompt_title};
use cm_instance::AgyListed;
use cm_store::ProviderConversation;
use jiff::Timestamp;

use super::AGY;

/// `None` for one of which nobody can say where or when it was.
pub(super) fn noted(listed: AgyListed) -> Option<ProviderConversation> {
    let time = |at: &Option<String>| at.as_deref()?.parse::<Timestamp>().ok();
    let created_at = time(&listed.created_at);
    let updated_at = time(&listed.updated_at).or(created_at)?;
    let first = listed.words.as_deref().map(as_sent);
    let first = first.as_deref().map(prompt_title);
    let preview = first.and_then(|first| {
        let of_a_paste = first.is_paste_only.then(String::new);
        first.title.or(of_a_paste)
    });
    let title = listed.title.map(|title| one_line(&title, MAX_TITLE));
    let is_folder = !listed.cwd.is_empty() && listed.cwd.len() <= MAX_CWD;
    is_folder.then(|| ProviderConversation {
        conversation: listed.conversation,
        provider: AGY,
        cwd: listed.cwd,
        title: title.filter(|title| !title.is_empty()),
        preview,
        is_headless: false,
        created_at: created_at.map_or(updated_at, |at| at.min(updated_at)),
        updated_at,
    })
}

/// Whether anybody ever spoke in it: one that was opened here is noted before that.
pub(super) fn is_spoken_in(noted: &ProviderConversation) -> bool {
    // Pictures alone have no words, and take their time.
    noted.title.is_some() || noted.preview.is_some() || noted.updated_at > noted.created_at
}

/// Whether noting `now` would change nothing of `known`.
pub(super) fn is_known(known: &ProviderConversation, now: &ProviderConversation) -> bool {
    let is_kept = |now: &Option<String>, known: &Option<String>| now.is_none() || now == known;
    known.conversation == now.conversation
        && known.cwd == now.cwd
        && is_kept(&now.title, &known.title)
        && is_kept(&now.preview, &known.preview)
        && known.updated_at >= now.updated_at
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn listed() -> AgyListed {
        AgyListed {
            conversation: "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b".into(),
            cwd: "/Users/me/app".into(),
            title: Some("Fix the\nlogin".into()),
            updated_at: Some("2026-12-31T07:20:00.123Z".into()),
            created_at: Some("2026-12-31T07:14:25Z".into()),
            words: Some("Fix the login page\nand its tests".into()),
            stamp: "1.2/".into(),
        }
    }

    #[test]
    fn has_its_own_times_and_never_the_beginning_of_all_time() {
        let one = noted(listed()).unwrap();
        assert_eq!(one.title.as_deref(), Some("Fix the login"));
        assert_eq!(one.preview.as_deref(), Some("Fix the login page"));
        assert_eq!(one.created_at.to_string(), "2026-12-31T07:14:25Z");
        assert_eq!(one.updated_at.to_string(), "2026-12-31T07:20:00.123Z");
        let of = |created_at: Option<&str>, updated_at: Option<&str>| {
            let times = noted(AgyListed {
                created_at: created_at.map(str::to_owned),
                updated_at: updated_at.map(str::to_owned),
                ..listed()
            })?;
            Some((times.created_at.to_string(), times.updated_at.to_string()))
        };
        let (early, late) = ("2026-12-31T07:14:25Z", "2026-12-31T07:20:00Z");
        let both = |at: &str| Some((at.to_owned(), at.to_owned()));
        assert_eq!(of(None, Some(late)), both(late));
        assert_eq!(of(Some(early), None), both(early));
        assert_eq!(of(Some(late), Some(early)), both(early));
        assert_eq!(of(None, None), None);
        assert_eq!(of(None, Some("yesterday")), None);
    }

    #[test]
    fn a_paste_alone_and_no_words_are_not_the_same() {
        let of = |words: Option<&str>| {
            let words = words.map(str::to_owned);
            noted(AgyListed { words, ..listed() }).unwrap().preview
        };
        assert_eq!(
            of(Some("<pasted_content>\n---\n</pasted_content>")).as_deref(),
            Some("")
        );
        assert_eq!(of(Some("")), None);
        assert_eq!(of(None), None);
        // What agy puts before it where it is to plan is none of the person's.
        assert_eq!(of(Some("/plan Fix it")).as_deref(), Some("Fix it"));
    }

    #[test]
    fn one_that_was_only_opened_is_not_spoken_in() {
        let spoken = noted(listed()).unwrap();
        let opened = ProviderConversation {
            title: None,
            preview: None,
            updated_at: spoken.created_at,
            ..spoken.clone()
        };
        assert!(is_spoken_in(&spoken) && !is_spoken_in(&opened));
        let pictures = ProviderConversation {
            updated_at: spoken.updated_at,
            ..opened
        };
        assert!(is_spoken_in(&pictures));
    }

    #[test]
    fn is_new_only_where_something_would_change() {
        let one = noted(listed()).unwrap();
        assert!(is_known(&one, &one));
        let silent = ProviderConversation {
            title: None,
            preview: None,
            ..one.clone()
        };
        assert!(is_known(&one, &silent) && !is_known(&silent, &one));
        let later = ProviderConversation {
            updated_at: Timestamp::now(),
            ..one.clone()
        };
        assert!(is_known(&later, &one) && !is_known(&one, &later));
    }
}
