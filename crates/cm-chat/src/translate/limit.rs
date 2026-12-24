//! The CLI's words for a turn a used-up limit ended, and which limit that was.

use cm_chat_proto::Timestamp;
use cm_chat_proto::desktop::DesktopUsageLimit;

use crate::wire::RateLimit;

const FULL: f64 = 100.0;

/// The limit whose end `detail`, a failed turn's words, waits for; none when anything else ended
/// it. A passing refusal of the API is none: it says so itself ("not your usage limit").
pub fn used_up_limit(
    detail: &str,
    windows: &[RateLimit],
    now: Timestamp,
) -> Option<DesktopUsageLimit> {
    let words = detail.trim_start().replace('\u{2019}', "'").to_lowercase();
    let is_out = ["you're out of extra usage", "you're out of usage credits"]
        .iter()
        .any(|words_for| words.starts_with(words_for));
    let limit = words
        .strip_prefix("you've hit your ")
        .and_then(|rest| rest.split_once("limit"))
        .map(|(name, _)| name)
        .filter(|name| !name.contains(['\n', '\u{b7}']))
        // The point within "Opus 5.6" ends no sentence.
        .filter(|name| !name.split_whitespace().any(|word| word.ends_with('.')));
    if limit.is_none() && !is_out {
        return None;
    }
    let named = limit.and_then(window_of);
    let told = windows
        .iter()
        .filter(|window| window.percent_used >= FULL)
        .filter(|window| named.is_none_or(|named| window.kind == named))
        .filter_map(|window| {
            let resets_at: Timestamp = window.resets_at.as_deref()?.parse().ok()?;
            (resets_at > now).then_some((resets_at, window.kind.as_str()))
        })
        // With several used up, it goes on once the last of them is over.
        .max();
    Some(DesktopUsageLimit {
        window: told.map(|(_, kind)| kind).or(named).map(ToOwned::to_owned),
        resets_at: told.map(|(resets_at, _)| resets_at),
    })
}

/// Claude Code's own name for the window its words name.
fn window_of(name: &str) -> Option<&'static str> {
    let mut words = name.split_whitespace();
    match (words.next()?, words.next()) {
        ("5-hour" | "session", None) => Some("five_hour"),
        ("weekly", None) => Some("seven_day"),
        // A model may be named with its version.
        ("opus", _) => Some("seven_day_opus"),
        ("sonnet", _) => Some("seven_day_sonnet"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-23T00:00:00Z";
    const SOON: &str = "2026-12-23T03:00:00.000Z";
    const LATER: &str = "2026-12-26T00:51:00.000Z";

    fn window(kind: &str, percent_used: f64, resets_at: &str) -> RateLimit {
        RateLimit {
            kind: kind.into(),
            percent_used,
            resets_at: Some(resets_at.into()),
        }
    }

    fn read(detail: &str, windows: &[RateLimit]) -> Option<(Option<String>, Option<String>)> {
        let now = NOW.parse().expect("a time");
        used_up_limit(detail, windows, now)
            .map(|limit| (limit.window, limit.resets_at.map(|at| at.to_string())))
    }

    #[test]
    fn knows_a_used_up_limit_by_how_the_words_begin() {
        let both = [
            window("five_hour", 100.0, SOON),
            window("seven_day", 100.0, LATER),
        ];
        let first = Some((
            Some("five_hour".into()),
            Some("2026-12-23T03:00:00Z".into()),
        ));
        let last = Some((
            Some("seven_day".into()),
            Some("2026-12-26T00:51:00Z".into()),
        ));
        let told = "You've hit your 5-hour limit \u{b7} resets 11am (Asia/Taipei)";
        assert_eq!(read(told, &both), first);
        assert_eq!(read(&told.replace('\'', "\u{2019}"), &both), first);
        assert_eq!(
            read(
                "You've hit your weekly limit \u{b7} resets Dec 26, 8:51am (Asia/Taipei)",
                &both
            ),
            last
        );
        // Without a name of its own, the one that ends last keeps it waiting.
        for words in [
            "You've hit your limit",
            "You've hit your usage limit",
            "You've hit your monthly spend limit \u{b7} /usage-credits to raise it",
            "You've hit your session spend limit",
            "You've hit your Fable 5.2 limit \u{b7} resets 11am",
            "You're out of extra usage \u{b7} resets 11am",
        ] {
            assert_eq!(read(words, &both), last, "{words}");
        }
    }

    #[test]
    fn knows_a_models_limit_with_or_without_its_version() {
        let all = [
            window("seven_day", 100.0, LATER),
            window("seven_day_opus", 100.0, SOON),
            window("seven_day_sonnet", 100.0, SOON),
        ];
        for (name, kind) in [
            ("Opus 5.6", "seven_day_opus"),
            ("Opus", "seven_day_opus"),
            ("Sonnet 5.6", "seven_day_sonnet"),
            ("Sonnet", "seven_day_sonnet"),
        ] {
            let words = format!("You've hit your {name} limit \u{b7} resets 3pm");
            let told = (Some(kind.into()), Some("2026-12-23T03:00:00Z".into()));
            assert_eq!(read(&words, &all), Some(told), "{words}");
        }
    }

    #[test]
    fn says_only_what_was_told() {
        let half = [window("five_hour", 60.0, SOON)];
        assert_eq!(
            read(
                "You've hit your Opus limit \u{b7} resets Dec 26, 8:51am",
                &half
            ),
            Some((Some("seven_day_opus".into()), None))
        );
        assert_eq!(read("You've hit your limit", &half), Some((None, None)));
        // A window that was over already is not what it waits for.
        let past = [window("five_hour", 100.0, "2026-12-22T23:00:00Z")];
        assert_eq!(
            read("You've hit your 5-hour limit", &past),
            Some((Some("five_hour".into()), None))
        );
    }

    #[test]
    fn takes_any_other_error_for_what_it_is() {
        let full = [window("five_hour", 100.0, SOON)];
        for words in [
            "API Error: Server is temporarily limiting requests (not your usage limit) \u{b7} Number of request tokens has exceeded your rate limit",
            "API Error: 529 Overloaded. This is a server-side issue, usually temporary",
            "Prompt is too long \u{b7} compacted as far as it can go",
            "Credit balance is too low",
            "The tool said: You've hit your 5-hour limit",
            "You've hit your head. There is no limit",
            "You've hit your stride. The limit is yours to set",
            "You've hit your goal for Opus 5.6. The limit stays as it was",
            "You've hit your stride with Opus 5.6 \u{b7} no limit in sight",
            "You've hit your gateway's requests.limit_per_minute",
            "",
        ] {
            assert_eq!(read(words, &full), None, "{words}");
        }
    }
}
