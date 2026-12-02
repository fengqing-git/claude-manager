//! The vendors asked of a stand-in server on 127.0.0.1 with credentials in a temporary home
//! folder: no test reads the user's own files or reaches a real vendor.

mod failures;
mod leaks;
mod pinning;
mod requests;
mod server;

use std::path::Path;

use jiff::Timestamp;

use super::Place;
use server::Server;

/// Distinctive, so a leak is easy to find.
const TOKEN: &str = "tok-SECRET-4f1c9e7a";
const DATE: &str = "Tue, 10 Nov 2026 08:00:00 GMT";
const KIMI_BODY: &str = r#"{"usages":{"limit_5h":{"used_ratio":0.25,"reset_time":"2026-11-10T22:00:00Z"},"limit_7d":{"used_ratio":0.5}}}"#;
const LOAD_BODY: &str = r#"{"cloudaicompanionProject":{"id":"proj-123"}}"#;
const GEMINI_BODY: &str = r#"{"buckets":[{"modelId":"gemini-3-flash","remainingFraction":0.75},{"modelId":"gemini-3-pro","remainingFraction":0.5}]}"#;
const DROID_BODY: &str = r#"{"limits":{"standard":{"fiveHour":{"usedPercent":20,"secondsRemaining":3600},"weekly":{"usedPercent":55}}}}"#;
const QODER_BODY: &str = r#"{"totalQuota":{"quotaSummary":{"usedValue":30,"limitValue":100}}}"#;

/// The place of `home` whose requests all go to `server`.
fn place(home: &Path, server: &Server, env: &[(&str, &str)]) -> Place {
    let mut place = Place::new(
        home.to_path_buf(),
        env.iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    );
    place.base = Some(server.url());
    place
}

fn write(home: &Path, relative: &str, contents: &str) {
    let path = home.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn kimi_credential(home: &Path, token: &str, expires_at: i64) {
    write(
        home,
        ".kimi-code/credentials/kimi-code.json",
        &format!(
            r#"{{"access_token":"{token}","refresh_token":"refresh-never","expires_at":{expires_at}}}"#
        ),
    );
}

fn gemini_credential(home: &Path, token: &str, expiry_date_ms: i64) {
    write(
        home,
        ".gemini/oauth_creds.json",
        &format!(
            r#"{{"access_token":"{token}","refresh_token":"refresh-never","expiry_date":{expiry_date_ms}}}"#
        ),
    );
}

/// A day from now, in seconds.
fn later() -> i64 {
    Timestamp::now().as_second() + 86_400
}

fn user_agent() -> String {
    format!("ClaudeManager/{}", cm_proto::VERSION)
}
