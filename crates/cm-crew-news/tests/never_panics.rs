//! Whatever a member, a title or a newer daemon puts in the news, reading it never panics, and
//! what it does not know stays as it came.

use cm_crew_news::{Entry, News, read};
use proptest::prelude::*;

const HEAD: &str = "[Crew update]\nNews of this goal's tasks.\n";

/// Pieces of the daemon's sentences, its markers, and characters that are odd to read.
fn fragment() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("前端 asks about ".to_owned()),
        Just(" asks to run a command for ".to_owned()),
        Just(" reports done, not verified yet: ".to_owned()),
        Just(" stopped on ".to_owned()),
        Just("“登入頁”".to_owned()),
        Just("“".to_owned()),
        Just("”".to_owned()),
        Just(" (t00001)".to_owned()),
        Just(" (variant 1 of 2)".to_owned()),
        Just(" (variant 99999999999 of 2)".to_owned()),
        Just("Work (前端, 後端)".to_owned()),
        Just(" on its Claude/GPT models (".to_owned()),
        Just("; its cards on other models keep working: ".to_owned()),
        Just(" is at its usage limit until 2026-12-06T13:26:00Z.".to_owned()),
        Just(" has used 95% of its 5-hour limit, resets x.".to_owned()),
        Just(" runs out of its Claude/GPT weekly usage at about x at this rate.".to_owned()),
        Just("The pilot of goal “舊” (o1) moved these tasks to this goal: ".to_owned()),
        Just(" and 4294967296 more".to_owned()),
        Just("Job j1 ended with exit code -99999999999:".to_owned()),
        Just("Review of “x” (t00001): ".to_owned()),
        Just("The person answered your question:".to_owned()),
        Just("Their answer, the person's own words:".to_owned()),
        Just("Verdict: ready, comments: 99999999999.".to_owned()),
        Just("Its tasks here wait and go on by themselves: t00001.".to_owned()),
        Just("Cards with room now: , .".to_owned()),
        Just("<data 0123456789ab>".to_owned()),
        Just("</data 0123456789ab>".to_owned()),
        Just("<data >".to_owned()),
        Just("Next: ".to_owned()),
        Just("3 more come after this.".to_owned()),
        Just("> ".to_owned()),
        Just(">".to_owned()),
        Just(".".to_owned()),
        Just(", ".to_owned()),
        Just("\n".to_owned()),
        Just("\n\n".to_owned()),
        Just("\r".to_owned()),
        Just("\r\n".to_owned()),
        Just("\u{2028}".to_owned()),
        Just("\u{feff}".to_owned()),
        Just("\u{85}".to_owned()),
        Just("\u{202e}".to_owned()),
        Just("\u{0}".to_owned()),
        Just("\u{1f600}".to_owned()),
        Just("é".to_owned()),
        Just("１２".to_owned()),
        "[0-9]{1,12}",
        any::<String>(),
    ]
}

fn assert_sound(news: &News) {
    for Entry {
        said,
        parts,
        original,
    } in &news.entries
    {
        if said.is_none() {
            assert!(parts.is_empty());
        }
        assert!(!original.contains('\r'));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn reads_any_text(text in any::<String>()) {
        let _ = read(&text);
        if let Some(news) = read(&format!("{HEAD}{text}")) {
            assert_sound(&news);
        }
    }

    #[test]
    fn reads_the_daemons_words_put_together_any_way(
        pieces in prop::collection::vec(fragment(), 0..40),
    ) {
        let text = format!("{HEAD}{}", pieces.concat());
        let news = read(&text).expect("it starts as news does");
        assert_sound(&news);
    }
}

#[test]
fn reads_a_line_as_long_as_one_telling_holds() {
    let title = "長".repeat(60_000);
    let text = format!("{HEAD}\n前端 asks about “{title}” (t00001):\nNext: answer it.\n");
    let news = read(&text).expect("news");
    assert_eq!(news.entries.len(), 1);
    assert!(news.entries[0].said.is_some());
}

#[test]
fn reads_a_data_block_that_never_ends() {
    let text = format!("{HEAD}\n前端 asks about “x” (t00001):\n<data 0a>\nWhich font?\n\n");
    let news = read(&text).expect("news");
    assert_eq!(news.entries.len(), 1);
    assert_eq!(news.entries[0].parts[0].text, "Which font?");
}
