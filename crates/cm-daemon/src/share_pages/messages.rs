//! What Claude reads when something is refused: the reason in words, and what to do about it.
//! Refusals found here and the server's own read the same.

use cm_proto::ErrorCode;
use jiff::{SignedDuration, Timestamp};

use super::collect::Unreadable;
use super::pack::Refused;
use super::rules::{self, MAX_DEPTH, MAX_FILE_BYTES, MAX_FILES, MAX_PAGE_BYTES, Reason};
use crate::auth::Refusal;

pub(crate) const SIGNED_OUT: &str = "nobody is signed in to Claude Manager on this computer, so pages cannot be published or changed; tell the user to sign in to Claude Manager first";
pub(crate) const TURNED_OFF: &str =
    "the user turned this tool off for this account in Claude Manager";
pub(crate) const BUSY: &str = "another page is being published; try again in a moment";
pub(crate) const SOMEONE_ELSE: &str = "someone else signed in to Claude Manager on this computer meanwhile, so nothing was published or changed; tell the user";
/// The longest wait a rate limit is quoted with; the server's limit is per hour.
const MAX_RETRY_AFTER: u64 = 24 * 60 * 60;

/// A path or name as a message quotes it: on one line, not too long.
pub(crate) fn shown(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    if flat.chars().count() <= 200 {
        flat
    } else {
        format!("{}…", flat.chars().take(200).collect::<String>())
    }
}

/// Bytes as people read them.
pub(crate) fn size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    if bytes >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{} KB", bytes.div_ceil(KIB))
    } else {
        format!("{bytes} bytes")
    }
}

/// When `until` is, from `now`.
pub(crate) fn when(until: Timestamp, now: Timestamp) -> String {
    let seconds = until.duration_since(now).as_secs().max(0);
    let minutes = (seconds + 59) / 60;
    let at = Timestamp::from_second(until.as_second()).unwrap_or(until);
    match minutes {
        0 | 1 => format!("{at} (in about a minute)"),
        2..120 => format!("{at} (in about {minutes} minutes)"),
        120..2880 => format!("{at} (in about {} hours)", (minutes + 59) / 60),
        _ => format!("{at} (in about {} days)", (minutes + 1439) / 1440),
    }
}

fn file(path: &str, reason: Reason) -> String {
    let path = if path.is_empty() {
        "the given path".to_owned()
    } else {
        shown(path)
    };
    match reason {
        Reason::Type => format!(
            "{path} has a type a page may not hold; allowed are {}. Remove it or convert it, then publish again",
            rules::allowed_types()
        ),
        Reason::Name => format!(
            "{path} has a name a page may not use: every part of a path must start with a letter or digit and hold only letters, digits, '.', '_' and '-' (no spaces), at most {MAX_DEPTH} levels and 255 characters. Rename it and update the references to it"
        ),
        Reason::Size => format!(
            "{path} is larger than the {} a file may be; make it smaller",
            size(MAX_FILE_BYTES)
        ),
        Reason::Encoding => {
            format!("{path} is a text file but not UTF-8; save it as UTF-8")
        }
        Reason::Content => {
            format!("{path} does not hold what its extension says; fix the file or its extension")
        }
        Reason::Link => format!(
            "{path} is a symbolic link; links are not followed. Copy the real file there instead"
        ),
        Reason::Special => format!(
            "{path} is not a regular file or folder (a pipe, socket or device); remove it from the folder"
        ),
        Reason::Duplicate => format!(
            "{path} differs from another file only in upper and lower case; rename one of them"
        ),
    }
}

fn too_many_files() -> String {
    format!(
        "a page may hold at most {MAX_FILES} files; publish a smaller folder, such as only the build output"
    )
}

fn too_large() -> String {
    format!(
        "a page may hold at most {} of files; make the files smaller or publish fewer of them",
        size(MAX_PAGE_BYTES)
    )
}

fn no_entry() -> String {
    "the folder has no index.html at its top, which every link opens; add one or give the path of the folder that has it".into()
}

/// A page that could not be read from Linux.
pub(crate) fn unreadable(path: &str, error: &Unreadable) -> String {
    match error {
        Unreadable::Entry {
            path: inner,
            reason,
        } => {
            if inner.is_empty() {
                file(path, *reason)
            } else {
                file(inner, *reason)
            }
        }
        Unreadable::Missing => format!("{} does not exist in Linux", shown(path)),
        Unreadable::NotPage => format!(
            "{} is not an .html file; give an .html file, a folder with index.html at its top, or the html itself",
            shown(path)
        ),
        Unreadable::TooManyFiles => too_many_files(),
        Unreadable::TooLarge => too_large(),
        Unreadable::TooDeep(inner) => format!(
            "{} is nested too deeply: a page's paths may have at most {MAX_DEPTH} levels",
            shown(inner)
        ),
        Unreadable::TooManyEntries => format!(
            "{} holds too many files and folders (hidden ones included); publish only the folder with the page",
            shown(path)
        ),
        Unreadable::Failed(inner) if !inner.is_empty() => {
            format!("{} could not be read in Linux", shown(inner))
        }
        Unreadable::Failed(_) => format!("{} could not be read in Linux", shown(path)),
        Unreadable::TimedOut => format!("reading {} in Linux took too long", shown(path)),
    }
}

/// A page whose files break the rules.
pub(crate) fn refused(error: &Refused) -> String {
    match error {
        Refused::File { path, reason } => file(path, *reason),
        Refused::NoEntry => no_entry(),
        Refused::TooManyFiles => too_many_files(),
        Refused::TooLarge => too_large(),
    }
}

/// A refusal of the share server.
pub(crate) fn server(refusal: &Refusal, now: Timestamp) -> String {
    let number = |key: &str| {
        refusal
            .param(key)
            .and_then(|value| value.parse::<u64>().ok())
    };
    match refusal.code.as_deref() {
        Some("page_quota_exceeded") => {
            let limit = number("limit").map_or_else(|| "their allowance".to_owned(), size);
            let used = number("used").map_or_else(String::new, |used| format!(" They use {} now", size(used)));
            let needed = number("needed").map_or_else(String::new, |needed| format!(" and this page needs {}.", size(needed)));
            format!(
                "the user's pages may take at most {limit} together.{used}{needed} Ask the user whether to delete pages they no longer need (list_pages shows them; delete_page only with their agreement), or make this page smaller"
            )
        }
        Some("page_limit_reached") => {
            let limit = number("limit").map_or_else(|| "the most".to_owned(), |limit| limit.to_string());
            format!(
                "the user already has {limit} pages, the most allowed. Ask the user whether to delete pages they no longer need (list_pages shows them; delete_page only with their agreement), or replace one with update_page"
            )
        }
        Some("page_file_rejected") => {
            let path = refusal.param("path").unwrap_or_default();
            match refusal.param("reason") {
                Some("entry") => no_entry(),
                Some(reason) => match Reason::from_server(reason) {
                    Some(reason) => file(path, reason),
                    None => format!("the share server refused {}", shown(path)),
                },
                None => format!("the share server refused {}", shown(path)),
            }
        }
        Some("page_too_large") if refusal.param("unit") == Some("files") => too_many_files(),
        Some("page_too_large") => too_large(),
        Some("page_locked") => "Claude Manager's staff turned this page off; it cannot be turned on again from here. Tell the user".into(),
        Some("rate_limited") => {
            let seconds = number("retryAfter").unwrap_or(3600).min(MAX_RETRY_AFTER);
            let next = i64::try_from(seconds)
                .ok()
                .and_then(|seconds| now.checked_add(SignedDuration::from_secs(seconds)).ok())
                .map_or_else(|| "a while".to_owned(), |at| when(at, now));
            format!(
                "the share server takes at most 30 new uploads an hour from one person; the next can be made after {next}. Do not retry before then; tell the user"
            )
        }
        Some("subscription_expired") => "the user's Claude Manager subscription has ended, and publishing needs an active one; tell the user".into(),
        Some("disk_space_low") => "the share server is short of space right now; nothing was published. Try again later, or tell the user".into(),
        Some("not_found") => "no page of the user's has that id; list_pages shows their pages".into(),
        Some("invalid_request") if refusal.param("field") == Some("expiresAt") => {
            "the expiry must be in the future and at most ten years away".into()
        }
        Some("invalid_request") if refusal.param("field") == Some("title") => format!(
            "the title must be one line of 1 to {} characters, without invisible or direction marks",
            rules::MAX_TITLE
        ),
        Some("invalid_request") if refusal.param("reason") == Some("archive") => "the share server could not read the packed page; nothing was published. Try once more, or tell the user".into(),
        _ => match refusal.error.code {
            ErrorCode::AuthRequired => SIGNED_OUT.into(),
            ErrorCode::ServerUnreachable => "the Claude Manager server could not be reached; nothing was changed. Try once more later, or tell the user".into(),
            _ => format!("the share server refused: {}", refusal.error.message),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_proto::ApiError;

    use super::*;

    fn refusal(code: &str, params: &[(&str, &str)]) -> Refusal {
        Refusal {
            error: ApiError::internal("the account server could not complete the request"),
            code: Some(code.into()),
            params: params
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn now() -> Timestamp {
        "2026-11-20T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn server_refusals_say_what_to_do() {
        let quota = server(
            &refusal(
                "page_quota_exceeded",
                &[
                    ("limit", "52428800"),
                    ("used", "50331648"),
                    ("needed", "3145728"),
                ],
            ),
            now(),
        );
        for words in [
            "at most 50.0 MB",
            "48.0 MB now",
            "needs 3.0 MB",
            "delete_page only with their agreement",
        ] {
            assert!(quota.contains(words), "{words}: {quota}");
        }
        let rejected = server(
            &refusal(
                "page_file_rejected",
                &[("path", "run.sh"), ("reason", "type")],
            ),
            now(),
        );
        assert!(rejected.starts_with("run.sh has a type"), "{rejected}");
        assert!(rejected.contains("html, htm, css"), "{rejected}");
        assert!(
            server(
                &refusal("page_file_rejected", &[("reason", "entry")]),
                now()
            )
            .contains("no index.html")
        );
        assert!(
            server(&refusal("page_limit_reached", &[("limit", "100")]), now())
                .contains("already has 100 pages")
        );
        let limited = server(&refusal("rate_limited", &[("retryAfter", "5400")]), now());
        assert!(
            limited.contains("2026-11-20T13:30:00Z (in about 90 minutes)"),
            "{limited}"
        );
        assert!(limited.contains("Do not retry"));
        for huge in [
            "18446744073709551615",
            "9223372036854775807",
            "999999999999",
        ] {
            let limited = server(&refusal("rate_limited", &[("retryAfter", huge)]), now());
            assert!(
                limited.contains("2026-11-21T12:00:00Z (in about 24 hours)"),
                "{limited}"
            );
        }
        let latest = Timestamp::MAX - SignedDuration::from_secs(10);
        assert!(
            server(&refusal("rate_limited", &[("retryAfter", "3600")]), latest)
                .contains("after a while")
        );
        assert!(server(&refusal("page_locked", &[]), now()).contains("staff"));
        assert!(
            server(
                &refusal("page_too_large", &[("limit", "200"), ("unit", "files")]),
                now()
            )
            .contains("at most 200 files")
        );
        assert!(
            server(
                &refusal(
                    "page_too_large",
                    &[("limit", "20971520"), ("unit", "bytes")]
                ),
                now()
            )
            .contains("20.0 MB of files")
        );
        assert!(
            server(
                &refusal(
                    "invalid_request",
                    &[("field", "uploadId"), ("reason", "archive")]
                ),
                now()
            )
            .contains("could not read the packed page")
        );
        assert!(
            server(&refusal("subscription_expired", &[]), now()).contains("subscription has ended")
        );
        assert!(server(&refusal("disk_space_low", &[]), now()).contains("short of space"));
        assert!(
            server(
                &refusal("invalid_request", &[("field", "expiresAt")]),
                now()
            )
            .contains("ten years")
        );
        let unreachable = Refusal {
            error: ApiError::new(ErrorCode::ServerUnreachable, "x"),
            code: None,
            params: BTreeMap::new(),
        };
        assert!(server(&unreachable, now()).contains("could not be reached"));
        let signed_out = Refusal {
            error: ApiError::new(ErrorCode::AuthRequired, "x"),
            code: None,
            params: BTreeMap::new(),
        };
        assert_eq!(server(&signed_out, now()), SIGNED_OUT);
    }

    #[test]
    fn local_refusals_name_the_file_and_the_fix() {
        assert!(
            refused(&Refused::File {
                path: "a b.css".into(),
                reason: Reason::Name
            })
            .contains("no spaces")
        );
        assert!(refused(&Refused::TooManyFiles).contains("at most 200 files"));
        assert!(refused(&Refused::TooLarge).contains("20.0 MB"));
        assert!(
            unreadable(
                "/srv/site",
                &Unreadable::Entry {
                    path: "logo.png".into(),
                    reason: Reason::Link
                }
            )
            .starts_with("logo.png is a symbolic link")
        );
        assert!(
            unreadable(
                "/srv/site",
                &Unreadable::Entry {
                    path: String::new(),
                    reason: Reason::Link
                }
            )
            .starts_with("/srv/site is a symbolic link")
        );
        assert!(unreadable("/srv/x.txt", &Unreadable::NotPage).contains("not an .html file"));
        assert!(unreadable("/srv/x", &Unreadable::Missing).contains("does not exist"));
        assert_eq!(shown(&"é".repeat(300)).chars().count(), 201);
        assert_eq!(size(1536), "2 KB");
        assert_eq!(size(12), "12 bytes");
        let later = now() + SignedDuration::from_hours(72);
        assert!(when(later, now()).ends_with("(in about 3 days)"));
    }
}
