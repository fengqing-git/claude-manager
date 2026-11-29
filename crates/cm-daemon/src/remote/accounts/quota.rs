//! An account's usage windows as the overview carries them, and what they come to: the same
//! thresholds and the same choice of the deciding window as the scheduler of delegated tasks
//! (`team/quota/book.rs`), but every window apart, the model's weekly ones included. A window
//! nobody read is left out; an account with none is `unknown`.

use cm_remote::api::{
    AccountQuota, MAX_QUOTA_WINDOWS, QuotaSpan, QuotaState, QuotaWindow, is_quota_kind, quota_model,
};

use crate::team::UsageWindow;

const _: () = assert!(
    cm_remote::api::NEARLY_FULL_FIVE_HOUR_PERCENT == cm_proto::NEARLY_FULL_FIVE_HOUR_PERCENT
        && cm_remote::api::NEARLY_FULL_WEEKLY_PERCENT == cm_proto::NEARLY_FULL_WEEKLY_PERCENT,
    "the phones and the scheduler share their thresholds"
);

/// The windows that are subscription windows, in the order to show them.
pub(super) fn shown(windows: &[UsageWindow]) -> Vec<&UsageWindow> {
    let mut shown: Vec<&UsageWindow> = windows
        .iter()
        .filter(|window| {
            is_quota_kind(&window.kind) && QuotaSpan::of_kind(&window.kind) != QuotaSpan::Unknown
        })
        .collect();
    shown.sort_by_key(|window| (order(&window.kind), window.kind.clone()));
    shown.truncate(MAX_QUOTA_WINDOWS);
    shown
}

/// The 5-hour window, then every model's weekly one, then each model's.
fn order(kind: &str) -> u8 {
    match (QuotaSpan::of_kind(kind), quota_model(kind)) {
        (QuotaSpan::FiveHour, _) => 0,
        (QuotaSpan::Weekly, None) => 1,
        _ => 2,
    }
}

pub(super) fn quota_of(windows: &[UsageWindow]) -> AccountQuota {
    let shown = shown(windows);
    let carried: Vec<QuotaWindow> = shown.iter().map(|window| carry(window)).collect();
    let limited = shown
        .iter()
        .filter(|window| window.is_limited)
        .max_by_key(|window| window.limited_until);
    if let Some(limited) = limited {
        return AccountQuota {
            state: QuotaState::Limited,
            windows: carried,
            window: Some(limited.kind.clone()),
            until: Some(limited.limited_until),
        };
    }
    // Of two nearly full, the weekly one decides: it lasts longer.
    let nearly_full = shown
        .iter()
        .filter(|window| is_nearly_full(window))
        .max_by_key(|window| {
            (
                QuotaSpan::of_kind(&window.kind) == QuotaSpan::Weekly,
                window.used_percent,
            )
        });
    if let Some(nearly_full) = nearly_full {
        return AccountQuota {
            state: QuotaState::NearlyFull,
            windows: carried,
            window: Some(nearly_full.kind.clone()),
            until: nearly_full.resets_at,
        };
    }
    AccountQuota {
        state: if carried.is_empty() {
            QuotaState::Unknown
        } else {
            QuotaState::Available
        },
        windows: carried,
        window: None,
        until: None,
    }
}

fn is_nearly_full(window: &UsageWindow) -> bool {
    let threshold = QuotaSpan::of_kind(&window.kind).nearly_full_percent();
    matches!((window.used_percent, threshold), (Some(used), Some(threshold)) if used >= threshold)
}

fn carry(window: &UsageWindow) -> QuotaWindow {
    QuotaWindow {
        kind: window.kind.clone(),
        span: QuotaSpan::of_kind(&window.kind),
        model: quota_model(&window.kind),
        used_percent: if window.is_limited {
            Some(100)
        } else {
            window.used_percent
        },
        resets_at: window.resets_at,
        is_limited: window.is_limited,
        observed_at: window.observed_at,
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
    }

    fn window(kind: &str, used: u8, resets: i64) -> UsageWindow {
        UsageWindow {
            kind: kind.to_owned(),
            used_percent: Some(used),
            resets_at: Some(at(resets)),
            is_limited: used >= 100,
            observed_at: at(0),
            limited_until: at(resets),
        }
    }

    #[test]
    fn nothing_read_is_unknown_and_never_a_guess() {
        let quota = quota_of(&[]);
        assert_eq!(quota.state, QuotaState::Unknown);
        assert!(quota.windows.is_empty() && quota.until.is_none());
        let extra = quota_of(&[window("spend_limit", 40, 60)]);
        assert_eq!(
            extra.state,
            QuotaState::Unknown,
            "not a subscription window"
        );
    }

    #[test]
    fn windows_come_five_hour_first_then_weekly_then_each_models() {
        let quota = quota_of(&[
            window("seven_day_opus", 35, 600),
            window("seven_day", 61, 600),
            window("five_hour", 42, 120),
        ]);
        let kinds: Vec<&str> = quota.windows.iter().map(|w| w.kind.as_str()).collect();
        assert_eq!(kinds, ["five_hour", "seven_day", "seven_day_opus"]);
        assert_eq!(quota.state, QuotaState::Available);
        assert_eq!(quota.windows[2].model.as_deref(), Some("opus"));
        assert_eq!(quota.windows[2].span, QuotaSpan::Weekly);
    }

    #[test]
    fn a_reached_limit_decides_and_the_later_one_wins() {
        let quota = quota_of(&[
            window("five_hour", 100, 120),
            window("seven_day_opus", 100, 3000),
            window("seven_day", 70, 3000),
        ]);
        assert_eq!(quota.state, QuotaState::Limited);
        assert_eq!(quota.window.as_deref(), Some("seven_day_opus"));
        assert_eq!(quota.until, Some(at(3000)));
        assert_eq!(quota.windows[0].used_percent, Some(100));
    }

    #[test]
    fn nearly_full_follows_the_schedulers_thresholds() {
        let five = quota_of(&[window("five_hour", 90, 60), window("seven_day", 94, 900)]);
        assert_eq!(five.state, QuotaState::NearlyFull);
        assert_eq!(five.window.as_deref(), Some("five_hour"));
        assert_eq!(five.until, Some(at(60)));
        let both = quota_of(&[window("five_hour", 95, 60), window("seven_day", 95, 900)]);
        assert_eq!(both.window.as_deref(), Some("seven_day"));
        let room = quota_of(&[window("five_hour", 89, 60), window("seven_day", 94, 900)]);
        assert_eq!(room.state, QuotaState::Available);
        assert!(room.window.is_none());
    }
}
