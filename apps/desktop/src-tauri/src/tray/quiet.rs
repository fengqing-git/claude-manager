//! The menu bar extra's 「勿擾」: the app's notices stay away for an hour or until the morning
//! (`docs/desktop.md`〈通知小窗〉). The background service keeps the time (`deskNotice.setQuiet`)
//! and says when it is over; the row says until when it is quiet.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cm_model::{Language, NoticePreferences};
use cm_proto::DeskQuiet;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tauri::menu::{Submenu, SubmenuBuilder};
use tauri::{AppHandle, Runtime};

use crate::menu::{Label, MenuCommand};

/// How often the row is looked at while it says 「明天」.
const LOOK: Duration = Duration::from_secs(60);
const END: (MenuCommand, Label) = (MenuCommand::Quiet(None), Label::QuietEnd);
const LENGTHS: [(MenuCommand, Label); 2] = [
    (MenuCommand::Quiet(Some(DeskQuiet::Hour)), Label::QuietHour),
    (
        MenuCommand::Quiet(Some(DeskQuiet::Morning)),
        Label::QuietMorning,
    ),
];

/// Whether the notices can be kept quiet, and until when they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quiet {
    /// The person has notices off, or nobody has said yet: no row.
    NotOffered,
    Off,
    Until(Timestamp),
}

impl Quiet {
    pub(crate) fn of(notices: &NoticePreferences) -> Self {
        if !notices.is_on {
            return Self::NotOffered;
        }
        notices.quiet_until.map_or(Self::Off, Self::Until)
    }

    /// Until when it is quiet at `now`. Once that is past it is not, though the background
    /// service has yet to say so.
    fn end(self, now: Timestamp) -> Option<Timestamp> {
        match self {
            Self::Until(end) if end > now => Some(end),
            _ => None,
        }
    }
}

/// Counts the rows; only the latest is in the extra.
static ROWS: AtomicU64 = AtomicU64::new(0);

/// The row, with what can be chosen under it.
pub(super) fn row<R: Runtime>(
    app: &AppHandle<R>,
    quiet: Quiet,
    language: Language,
) -> tauri::Result<Option<Submenu<R>>> {
    let number = ROWS.fetch_add(1, Ordering::Relaxed) + 1;
    if quiet == Quiet::NotOffered {
        return Ok(None);
    }
    let (now, zone) = (Timestamp::now(), TimeZone::system());
    let end = quiet.end(now);
    let mut row = SubmenuBuilder::new(app, title(end, now, &zone, language));
    for (command, label) in choices(end.is_some()) {
        row = row.text(command.id(), label.text(language));
        if command == END.0 {
            row = row.separator();
        }
    }
    let row = row.build()?;
    if let Some(end) = end
        && is_tomorrow(end, now, &zone)
    {
        rename_after_midnight(row.clone(), number, end, language);
    }
    Ok(Some(row))
}

/// What can be chosen: to end quiet while it is, and how long it lasts from now on.
fn choices(is_quiet: bool) -> Vec<(MenuCommand, Label)> {
    is_quiet.then_some(END).into_iter().chain(LENGTHS).collect()
}

/// 「勿擾」, and while it is quiet until when, by the clock in `zone`. Menus use title case in
/// English.
fn title(end: Option<Timestamp>, now: Timestamp, zone: &TimeZone, language: Language) -> String {
    let Some(end) = end else {
        return Label::Quiet.text(language).to_owned();
    };
    let is_tomorrow = is_tomorrow(end, now, zone);
    let end = end.to_zoned(zone.clone());
    let time = end.strftime("%H:%M");
    match (language, is_tomorrow) {
        (Language::En, false) => format!("Do Not Disturb Until {time}"),
        (Language::En, true) => format!("Do Not Disturb Until {time} Tomorrow"),
        (Language::ZhTw, false) => format!("勿擾中，到 {time}"),
        (Language::ZhTw, true) => format!("勿擾中，到明天 {time}"),
        (Language::ZhCn, false) => format!("免打扰中，到 {time}"),
        (Language::ZhCn, true) => format!("免打扰中，到明天 {time}"),
        (Language::Ja, false) => format!("おやすみモード中（{time} まで）"),
        (Language::Ja, true) => format!("おやすみモード中（明日 {time} まで）"),
    }
}

/// Quiet lasts a day at the most ([`DeskQuiet`]), so an end that is not today is tomorrow.
fn is_tomorrow(end: Timestamp, now: Timestamp, zone: &TimeZone) -> bool {
    let day = |time: Timestamp| time.to_zoned(zone.clone()).date();
    day(end) != day(now)
}

/// Takes 「明天」 out of the row once it is today, when nothing else draws the extra again. By
/// the minute, since a timer for midnight would stand still while the computer sleeps.
fn rename_after_midnight<R: Runtime>(
    row: Submenu<R>,
    number: u64,
    end: Timestamp,
    language: Language,
) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(LOOK).await;
            if ROWS.load(Ordering::Relaxed) != number {
                return;
            }
            let (now, zone) = (Timestamp::now(), TimeZone::system());
            if is_tomorrow(end, now, &zone) {
                continue;
            }
            if let Err(error) = row.set_text(title(Some(end), now, &zone, language)) {
                tracing::debug!(%error, "could not rename the row about quiet notices");
            }
            return;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> Timestamp {
        time.parse().unwrap()
    }

    fn taipei() -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(8))
    }

    #[test]
    fn is_offered_while_notices_are_on() {
        let notices = NoticePreferences::default();
        assert_eq!(Quiet::of(&notices), Quiet::Off);
        let end = at("2026-12-22T16:00:00Z");
        let quiet = NoticePreferences {
            quiet_until: Some(end),
            ..notices
        };
        assert_eq!(Quiet::of(&quiet), Quiet::Until(end));
        let off = NoticePreferences {
            is_on: false,
            ..quiet
        };
        assert_eq!(Quiet::of(&off), Quiet::NotOffered);
    }

    #[test]
    fn is_over_at_its_end_whether_or_not_the_service_has_said_so() {
        let end = at("2026-12-22T16:00:00Z");
        let quiet = Quiet::Until(end);
        assert_eq!(quiet.end(at("2026-12-22T15:59:59Z")), Some(end));
        assert_eq!(quiet.end(end), None);
        assert_eq!(quiet.end(at("2026-12-23T00:00:00Z")), None);
        assert_eq!(Quiet::Off.end(at("2026-12-22T15:59:59Z")), None);
    }

    #[test]
    fn offers_its_end_only_while_it_is_quiet() {
        let ids = |is_quiet| -> Vec<String> {
            let choices = choices(is_quiet);
            choices.iter().map(|(command, _)| command.id()).collect()
        };
        assert_eq!(ids(false), ["quietHour", "quietMorning"]);
        assert_eq!(ids(true), ["quietEnd", "quietHour", "quietMorning"]);
    }

    #[test]
    fn says_until_when_by_the_clock_here() {
        // 14:30 in Taipei, where 16:00 UTC is midnight.
        let now = at("2026-12-22T06:30:00Z");
        let says = |end: &str, language| title(Some(at(end)), now, &taipei(), language);
        let (today, tomorrow) = ("2026-12-22T07:30:45Z", "2026-12-23T00:00:00Z");
        assert_eq!(says(today, Language::En), "Do Not Disturb Until 15:30");
        assert_eq!(says(today, Language::ZhTw), "勿擾中，到 15:30");
        assert_eq!(says(today, Language::ZhCn), "免打扰中，到 15:30");
        assert_eq!(says(today, Language::Ja), "おやすみモード中（15:30 まで）");
        assert_eq!(
            says(tomorrow, Language::En),
            "Do Not Disturb Until 08:00 Tomorrow"
        );
        assert_eq!(says(tomorrow, Language::ZhTw), "勿擾中，到明天 08:00");
        assert_eq!(says(tomorrow, Language::ZhCn), "免打扰中，到明天 08:00");
        assert_eq!(
            says(tomorrow, Language::Ja),
            "おやすみモード中（明日 08:00 まで）"
        );
        for &language in Language::ALL {
            assert_eq!(
                title(None, now, &taipei(), language),
                Label::Quiet.text(language)
            );
        }
    }

    #[test]
    fn tomorrow_is_today_after_midnight() {
        let end = at("2026-12-23T00:00:00Z");
        let says = |now: &str| title(Some(end), at(now), &taipei(), Language::ZhTw);
        assert_eq!(says("2026-12-22T15:59:59Z"), "勿擾中，到明天 08:00");
        assert_eq!(says("2026-12-22T16:00:00Z"), "勿擾中，到 08:00");
        // An hour from half past eleven at night, which is still afternoon elsewhere.
        let (late, end) = (at("2026-12-22T15:30:00Z"), at("2026-12-22T16:30:00Z"));
        assert!(is_tomorrow(end, late, &taipei()));
        assert!(!is_tomorrow(end, late, &TimeZone::UTC));
    }
}
