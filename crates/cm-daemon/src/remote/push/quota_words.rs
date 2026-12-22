//! The line a usage limit's notification shows on a phone that cannot word it itself, in the
//! phone's language: which window, and when it is back, in this computer's time zone; the
//! notification's title is the account's name.

use cm_remote::api::{QuotaSpan, quota_model};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::words::Language;

/// The line for a limit of `window` reached until `until` (`None` once it is back).
pub(crate) fn fallback(
    window: &str,
    until: Option<Timestamp>,
    language: &str,
    computer: &str,
    now: Timestamp,
    zone: &TimeZone,
) -> String {
    let head = line(window, until, Language::of(language), now, zone);
    [head.as_str(), computer]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The same without the computer it is on.
pub(crate) fn line(
    window: &str,
    until: Option<Timestamp>,
    language: Language,
    now: Timestamp,
    zone: &TimeZone,
) -> String {
    let named = window_name(window, language);
    match until {
        Some(until) => {
            let at = when(until, now, zone, language);
            match language {
                Language::TraditionalChinese => format!("{named}用完了，{at}恢復"),
                Language::SimplifiedChinese => format!("{named}用完了，{at}恢复"),
                Language::Japanese => format!("{named}を使い切りました。{at}に回復します"),
                Language::English => format!("{named} reached, back {at}"),
            }
        }
        None => match language {
            Language::TraditionalChinese => format!("{named}恢復了，可以繼續使用"),
            Language::SimplifiedChinese => format!("{named}恢复了，可以继续使用"),
            Language::Japanese => format!("{named}が回復しました"),
            Language::English => format!("{named} is back"),
        },
    }
}

pub(crate) fn window_name(window: &str, language: Language) -> String {
    let model = quota_model(window).map(|model| shown_model(&model));
    match (QuotaSpan::of_kind(window), model, language) {
        (QuotaSpan::FiveHour, _, Language::TraditionalChinese) => "5 小時額度".to_owned(),
        (QuotaSpan::FiveHour, _, Language::SimplifiedChinese) => "5 小时额度".to_owned(),
        (QuotaSpan::FiveHour, _, Language::Japanese) => "5 時間の利用枠".to_owned(),
        (QuotaSpan::FiveHour, _, Language::English) => "5-hour limit".to_owned(),
        (QuotaSpan::Weekly, None, Language::TraditionalChinese) => "本週額度".to_owned(),
        (QuotaSpan::Weekly, None, Language::SimplifiedChinese) => "本周额度".to_owned(),
        (QuotaSpan::Weekly, None, Language::Japanese) => "週間の利用枠".to_owned(),
        (QuotaSpan::Weekly, None, Language::English) => "Weekly limit".to_owned(),
        (QuotaSpan::Weekly, Some(model), Language::TraditionalChinese) => {
            format!("本週 {model} 額度")
        }
        (QuotaSpan::Weekly, Some(model), Language::SimplifiedChinese) => {
            format!("本周 {model} 额度")
        }
        (QuotaSpan::Weekly, Some(model), Language::Japanese) => format!("{model} の週間の利用枠"),
        (QuotaSpan::Weekly, Some(model), Language::English) => format!("Weekly {model} limit"),
        (QuotaSpan::Unknown, _, Language::TraditionalChinese) => "額度".to_owned(),
        (QuotaSpan::Unknown, _, Language::SimplifiedChinese) => "额度".to_owned(),
        (QuotaSpan::Unknown, _, Language::Japanese) => "利用枠".to_owned(),
        (QuotaSpan::Unknown, _, Language::English) => "Usage limit".to_owned(),
    }
}

/// `opus` → `Opus`, `sonnet_only` → `Sonnet only`.
fn shown_model(model: &str) -> String {
    let spaced = model.replace('_', " ");
    let mut characters = spaced.chars();
    match characters.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), characters.as_str()),
        None => spaced,
    }
}

/// `14:20` within a day, else with its date.
fn when(at: Timestamp, now: Timestamp, zone: &TimeZone, language: Language) -> String {
    let local = at.to_zoned(zone.clone());
    let time = format!("{:02}:{:02}", local.hour(), local.minute());
    let is_soon = at.duration_since(now) < jiff::SignedDuration::from_hours(20);
    if is_soon {
        return match language {
            Language::English => format!("at {time}"),
            _ => format!("{time} "),
        };
    }
    let (month, day) = (local.month(), local.day());
    match language {
        Language::TraditionalChinese | Language::SimplifiedChinese => {
            format!("{month} 月 {day} 日 {time} ")
        }
        Language::Japanese => format!("{month}月{day}日 {time} "),
        Language::English => format!("on {month}/{day} at {time}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn says_which_window_and_when_in_each_language() {
        let zone = TimeZone::get("Asia/Taipei").unwrap();
        let now = at("2026-11-22T04:00:00Z");
        let soon = Some(at("2026-11-22T06:20:00Z"));
        assert_eq!(
            fallback("five_hour", soon, "zh-Hant-TW", "MacBook Pro", now, &zone),
            "5 小時額度用完了，14:20 恢復 · MacBook Pro"
        );
        assert_eq!(
            fallback("five_hour", soon, "en", "Studio", now, &zone),
            "5-hour limit reached, back at 14:20 · Studio"
        );
        let later = Some(at("2026-11-26T01:00:00Z"));
        assert_eq!(
            fallback("seven_day_opus", later, "zh-Hans", "", now, &zone),
            "本周 Opus 额度用完了，11 月 26 日 09:00 恢复"
        );
        assert_eq!(
            fallback("seven_day", None, "ja", "Studio", now, &zone),
            "週間の利用枠が回復しました · Studio"
        );
        assert_eq!(
            fallback("seven_day_sonnet_only", None, "zh-TW", "", now, &zone),
            "本週 Sonnet only 額度恢復了，可以繼續使用"
        );
    }
}
