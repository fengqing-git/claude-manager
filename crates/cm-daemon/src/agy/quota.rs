//! An account's quota, as `agy usage --json` says it: the only official way to ask. Never asked
//! by the clock, and once for all who want it at the same time. With a key there is none.
//!
//! Which groups and limits there are is Google's to say: a small plan has a single one, for the
//! week. Whatever is not as expected is left out, and never read as nothing used.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_model::plain_text::plain_line;
use cm_proto::{
    ProviderQuota, ProviderQuotaGroup, ProviderQuotaWindow, ProviderSignIn, QuotaWindowKind,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;

use super::AGY;
use super::line::Line;
use super::look::JOINED;

/// Turn after turn it is asked for no more often than this.
const EVERY: Duration = Duration::from_secs(60);
const LIMIT: Duration = Duration::from_secs(60);
const FIVE_HOURS: u32 = 5 * 60;
const WEEK: u32 = 7 * 24 * 60;
const MAX_GROUPS: usize = 16;
const MAX_NAME: usize = 100;

impl Line {
    /// It is read once, soon: now, or once some time went by since the last reading began.
    pub(super) fn want_quota(self: &Arc<Self>) {
        if !self.is_running() || self.is_quota_due.swap(true, Ordering::AcqRel) {
            return;
        }
        let line = Arc::clone(self);
        tokio::spawn(async move {
            let last = *line.quota_read.lock().await;
            let wait = async {
                if let Some((began, _)) = last {
                    tokio::time::sleep_until(began + EVERY).await;
                }
            };
            let is_time = tokio::select! {
                () = line.shutdown.cancelled() => false,
                () = line.stopped() => false,
                () = wait => true,
            };
            // Whoever wants it from here on wants a newer one.
            line.is_quota_due.store(false, Ordering::Release);
            if is_time {
                line.read_quota().await;
            }
        });
    }

    /// Reads it now, for everybody who asks meanwhile. What could not be told stays as it was.
    pub(super) async fn read_quota(&self) {
        let asked = Instant::now();
        let mut read = self.quota_read.lock().await;
        let Some(known) = self.known() else {
            return;
        };
        let of = known.sign_ins;
        if read.is_some_and(|last| last.1 == of && last.0 + JOINED >= asked) {
            return;
        }
        let has_any = matches!(known.seen.sign_in, ProviderSignIn::Account { .. });
        if !has_any || known.is_suspended() || !self.is_installed() {
            return;
        }
        *read = Some((Instant::now(), of));
        let output = match self.ask_agy(&["usage", "--json"], LIMIT).await {
            Ok(output) if output.code == Some(0) => output,
            Ok(output) => {
                tracing::debug!(instance = %self.id, code = ?output.code, "an account's agy did not tell its quota");
                return;
            }
            Err(error) => {
                tracing::debug!(instance = %self.id, code = %error.code, "an account's agy could not be asked for its quota");
                return;
            }
        };
        let Some(quota) = parsed(&output.stdout, Timestamp::now()) else {
            tracing::warn!(instance = %self.id, "what an account's agy says of its quota could not be read");
            return;
        };
        self.learn(|known| known.take_quota(quota, of)).await;
    }
}

#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    name: String,
    #[serde(default)]
    buckets: Vec<Value>,
}

#[derive(Deserialize)]
struct Bucket {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    window: String,
    #[serde(default)]
    disabled: bool,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

/// `None` where it says nothing of any limit, or not in a way known here.
fn parsed(stdout: &str, now: Timestamp) -> Option<ProviderQuota> {
    let said: Value = serde_json::from_str(stdout.trim()).ok()?;
    // Printed for a slash command it stands inside the answer to that.
    let data = said.pointer("/command/data").unwrap_or(&said);
    let mut groups: Vec<ProviderQuotaGroup> = Vec::new();
    for group in data.get("groups")?.as_array()?.iter().take(MAX_GROUPS) {
        let Ok(group) = Group::deserialize(group) else {
            continue;
        };
        let windows: Vec<_> = group.buckets.iter().filter_map(window).collect();
        if windows.is_empty() {
            continue;
        }
        let name = plain_line(&group.name, MAX_NAME);
        let id = id_of(&name);
        if groups.iter().any(|known| known.id == id) {
            continue;
        }
        groups.push(ProviderQuotaGroup {
            id,
            is_reached: windows.iter().any(|window| window.percent == 100),
            name: (!name.is_empty()).then_some(name),
            windows,
        });
    }
    (!groups.is_empty()).then_some(ProviderQuota {
        provider: AGY,
        groups,
        plan: None,
        read_at: Some(now),
    })
}

/// `None` for one that does not count, and for one that does not say how much is left.
fn window(bucket: &Value) -> Option<ProviderQuotaWindow> {
    let bucket = Bucket::deserialize(bucket).ok()?;
    let left = bucket.remaining_fraction.filter(|left| left.is_finite())?;
    if bucket.disabled {
        return None;
    }
    let words = [bucket.window, bucket.id, bucket.name].join(" ");
    let (kind, minutes) = kind(&words.to_lowercase());
    Some(ProviderQuotaWindow {
        kind,
        percent: used(left),
        resets_at: bucket.reset_time.and_then(|time| time.parse().ok()),
        minutes,
    })
}

fn kind(words: &str) -> (QuotaWindowKind, Option<u32>) {
    let has = |any: &[&str]| any.iter().any(|word| words.contains(word));
    if has(&["week", "7d"]) {
        (QuotaWindowKind::Weekly, Some(WEEK))
    } else if has(&["5h", "5-hour", "five-hour", "5 hour", "five hour"]) {
        (QuotaWindowKind::FiveHour, Some(FIVE_HOURS))
    } else {
        (QuotaWindowKind::Other, None)
    }
}

/// In percent. All of it only once nothing is left: 100 says that nobody can go on.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a percentage first"
)]
fn used(left: f64) -> u8 {
    let left = left.clamp(0.0, 1.0);
    let percent = ((1.0 - left) * 100.0).round() as u8;
    if left > 0.0 { percent.min(99) } else { 100 }
}

/// `gemini` and `other` are what a conversation calls the two that everybody has, by its model
/// (`cm_chat::agy`).
fn id_of(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower == "gemini" || lower == "gemini models" {
        return "gemini".into();
    }
    if ["claude", "gpt", "third"]
        .iter()
        .any(|word| lower.contains(word))
    {
        return "other".into();
    }
    let word = |part: &str| part.chars().filter(char::is_ascii_alphanumeric).collect();
    let words: Vec<String> = lower
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .map(word)
        .filter(|word: &String| !word.is_empty())
        .collect();
    if words.is_empty() {
        return "unnamed".into();
    }
    words.join("_")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(said: &Value) -> Option<ProviderQuota> {
        parsed(&said.to_string(), Timestamp::UNIX_EPOCH)
    }

    fn whole() -> Value {
        json!({ "description": "made up", "groups": [
            { "name": "Gemini", "buckets": [
                { "id": "gemini-5h", "name": "5-hour limit", "window": "5h",
                  "remaining_fraction": 0.25, "reset_time": "2026-12-31T12:00:00Z" },
                { "id": "gemini-weekly", "name": "Weekly limit", "window": "weekly",
                  "remaining_fraction": 0.999 },
                { "id": "gemini-day", "name": "Daily", "remaining_fraction": 1 },
                { "id": "off", "name": "Weekly", "disabled": true, "remaining_fraction": 0 },
                { "id": "gemini-odd", "name": "Weekly" },
            ]},
            { "name": "Claude and GPT", "buckets": [
                { "name": "Weekly limit", "window": "7d", "remaining_fraction": 0 },
            ]},
            { "name": "Gemini Argon", "buckets": [{ "name": "Weekly", "remaining_fraction": 0.5 }]},
            { "name": "Nothing", "buckets": [] },
        ]})
    }

    #[test]
    fn each_group_has_its_own_windows() {
        let quota = read(&whole()).unwrap();
        let groups: Vec<_> = quota
            .groups
            .iter()
            .map(|group| {
                let windows = group.windows.iter();
                let windows: Vec<_> = windows.map(|one| (one.kind, one.percent)).collect();
                (group.id.as_str(), group.is_reached, windows)
            })
            .collect();
        let (five, week, other) = (
            QuotaWindowKind::FiveHour,
            QuotaWindowKind::Weekly,
            QuotaWindowKind::Other,
        );
        let expected = [
            ("gemini", false, vec![(five, 75), (week, 0), (other, 0)]),
            ("other", true, vec![(week, 100)]),
            ("gemini_argon", false, vec![(week, 50)]),
        ];
        assert_eq!(groups, expected);
        let first = &quota.groups[0].windows[0];
        assert_eq!(first.resets_at, "2026-12-31T12:00:00Z".parse().ok());
        assert_eq!(quota.read_at, Some(Timestamp::UNIX_EPOCH));
    }

    #[test]
    fn it_reads_the_same_inside_the_answer_to_a_slash_command() {
        let inside = json!({
            "status": "SUCCESS",
            "command": { "name": "usage", "data": whole() },
        });
        assert_eq!(read(&inside), read(&whole()));
    }

    /// As 1.6.6 answers on the smallest plan; the numbers are made up.
    #[test]
    fn a_plan_with_one_limit_has_one() {
        let said = json!({
            "conversation_id": "", "status": "SUCCESS", "num_turns": 0,
            "response": "Gemini Models\tWeekly Limit Remaining\t60%\t2027-01-04T12:00:00Z\n",
            "command": { "name": "usage", "data": {
                "description": "Within each group, models share a weekly limit.",
                "groups": [{
                    "name": "Gemini Models",
                    "description": "Models within this group: Gemini Helium, Gemini Hydrogen",
                    "buckets": [{
                        "id": "gemini-weekly", "name": "Weekly Limit Remaining",
                        "description": "You have used some of your weekly limit.",
                        "window": "weekly", "remaining_fraction": 0.6,
                        "reset_time": "2027-01-04T12:00:00Z",
                    }],
                }],
            }},
        });
        let expected = ProviderQuotaGroup {
            id: "gemini".into(),
            name: Some("Gemini Models".into()),
            windows: vec![ProviderQuotaWindow {
                kind: QuotaWindowKind::Weekly,
                percent: 40,
                resets_at: "2027-01-04T12:00:00Z".parse().ok(),
                minutes: Some(WEEK),
            }],
            is_reached: false,
        };
        assert_eq!(read(&said).unwrap().groups, [expected]);
    }

    #[test]
    fn only_what_is_used_up_reads_as_a_hundred() {
        for (left, percent) in [(0.0, 100), (0.001, 99), (0.5, 50), (1.0, 0), (7.0, 0)] {
            assert_eq!(used(left), percent, "{left}");
        }
    }

    #[test]
    fn what_says_nothing_of_a_limit_is_no_quota() {
        for said in [
            json!({}),
            json!([]),
            json!({ "groups": [] }),
            json!({ "groups": [{ "name": "Gemini", "buckets": [{ "name": "Weekly" }] }] }),
        ] {
            assert_eq!(read(&said), None, "{said}");
        }
        assert_eq!(parsed("not JSON", Timestamp::UNIX_EPOCH), None);
    }
}
