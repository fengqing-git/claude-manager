use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use secrecy::ExposeSecret;

use super::fixtures::{
    Dpapi, Password, Refuse, chrome_store, create_chrome_tables, encrypt_cbc, encrypt_gcm,
    firefox_profiles, firefox_store, insert_chrome, plain, sealed,
};
use super::*;

#[path = "decryption_tests.rs"]
mod decryption;

const SITES: [&str; 2] = ["qoder.com", "qoder.com.cn"];
const DAY: i64 = 86_400;

fn now() -> i64 {
    Timestamp::now().as_second()
}

fn refuse() -> (Refuse, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    (
        Refuse {
            asked: asked.clone(),
        },
        asked,
    )
}

fn header(session: Option<Session>) -> Option<(usize, String)> {
    session.map(|session| (session.site, session.cookie.expose_secret().to_owned()))
}

#[test]
fn hosts_are_the_site_and_its_subdomains_only() {
    for host in [".qoder.com", "qoder.com", "api.qoder.com", ".www.qoder.com"] {
        assert!(matches(host, "qoder.com"), "{host}");
    }
    for host in [
        "evilqoder.com",
        "qoder.com.evil",
        ".qoder.com.cn",
        "com",
        "",
    ] {
        assert!(!matches(host, "qoder.com"), "{host}");
    }
    let home = tempfile::tempdir().unwrap();
    let at = now() - 60;
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[
            plain(".qoder.com", "a", "1", at),
            plain("evilqoder.com", "evil", "x", at),
            plain("qoder.com", "b", "2", at),
            plain("qoder.com.evil", "evil2", "x", at),
            plain("api.qoder.com", "c", "3", at),
            plain(".qoder.com.cn", "cn", "x", at),
        ],
    );
    let (unlock, asked) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "a=1; b=2; c=3".to_owned()))
    );
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "plain values ask for no key"
    );
}

#[test]
fn expired_cookies_are_left_out_and_a_profile_with_none_left_is_passed_over() {
    let home = tempfile::tempdir().unwrap();
    let mut expired = plain("qoder.com", "old", "x", now());
    expired.expires = now() - 10;
    let mut session_cookie = plain("qoder.com", "session", "s", now() - 100);
    session_cookie.expires = 0;
    chrome_store(home.path(), "Chrome", "Default", 23, &[expired]);
    let profiles = firefox_profiles(home.path(), &["Profiles/a.default"]);
    let mut gone = plain("qoder.com", "gone", "x", now());
    gone.expires = now() - 10;
    firefox_store(
        &profiles[0],
        &[
            gone,
            session_cookie,
            plain("qoder.com", "live", "l", now() - 100),
        ],
        true,
    );
    let (unlock, _) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "session=s; live=l".to_owned()))
    );
}

#[test]
fn the_most_recently_used_profile_wins_across_browsers() {
    let home = tempfile::tempdir().unwrap();
    let base = now() - DAY;
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[plain("qoder.com", "who", "chrome-default", base)],
    );
    chrome_store(
        home.path(),
        "Chrome",
        "Profile 2",
        23,
        &[plain("qoder.com", "who", "chrome-2", base + 300)],
    );
    let profiles = firefox_profiles(home.path(), &["Profiles/a"]);
    firefox_store(
        &profiles[0],
        &[plain("qoder.com", "who", "firefox", base + 200)],
        false,
    );
    let (unlock, _) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "who=chrome-2".to_owned()))
    );
    chrome_store(
        home.path(),
        "Brave",
        "Default",
        23,
        &[plain("qoder.com", "who", "brave", base + 900)],
    );
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "who=brave".to_owned()))
    );
}

#[test]
fn the_international_site_comes_before_the_china_edition() {
    let home = tempfile::tempdir().unwrap();
    let profiles = firefox_profiles(home.path(), &["Profiles/a"]);
    firefox_store(
        &profiles[0],
        &[plain("qoder.com.cn", "cn", "1", now())],
        false,
    );
    let (unlock, _) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((1, "cn=1".to_owned()))
    );
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[plain(".qoder.com", "intl", "2", now() - DAY)],
    );
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "intl=2".to_owned())),
        "even when the China edition's cookie is newer"
    );
}

#[test]
fn nothing_is_a_session_when_no_browser_has_the_site() {
    let home = tempfile::tempdir().unwrap();
    let (unlock, asked) = refuse();
    assert!(session(home.path(), &SITES, &unlock).is_none());
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[plain("example.com", "a", "1", now())],
    );
    assert!(session(home.path(), &SITES, &unlock).is_none());
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[test]
fn rows_only_in_the_write_ahead_log_are_read_from_the_copy() {
    let home = tempfile::tempdir().unwrap();
    let store = chrome_store(home.path(), "Chrome", "Default", 23, &[]);
    std::fs::remove_file(&store).unwrap();
    let connection = rusqlite::Connection::open(&store).unwrap();
    connection
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    create_chrome_tables(&connection, 23);
    insert_chrome(&connection, &[plain("qoder.com", "wal", "only", now())]);
    assert!(copy::beside(&store, "-wal").is_file());
    let (unlock, _) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "wal=only".to_owned()))
    );
    drop(connection);
}

#[test]
fn names_and_values_that_could_break_the_header_are_never_sent() {
    assert!(is_sendable("sid", "abc-123_=+/"));
    assert!(!is_sendable("", "x"));
    assert!(!is_sendable("a=b", "x"));
    assert!(!is_sendable("a;b", "x"));
    assert!(!is_sendable("sid", "x\r\nInjected: 1"));
    assert!(!is_sendable("sid", "x; other=1"));
    let home = tempfile::tempdir().unwrap();
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[
            plain("qoder.com", "bad;name", "x", now()),
            plain("qoder.com", "ok", "1", now()),
        ],
    );
    let (unlock, _) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "ok=1".to_owned()))
    );
}

#[test]
fn profiles_are_tried_default_first_then_by_number() {
    let home = tempfile::tempdir().unwrap();
    for profile in [
        "Profile 10",
        "Profile 2",
        "Default",
        "Profile x",
        "System Profile",
    ] {
        chrome_store(home.path(), "Chrome", profile, 23, &[]);
    }
    let chrome = chromium::browsers(home.path()).into_iter().next().unwrap();
    let names: Vec<String> = chrome
        .stores()
        .iter()
        .map(|store| {
            let profile = if cfg!(windows) {
                store.parent().unwrap().parent().unwrap()
            } else {
                store.parent().unwrap()
            };
            profile.file_name().unwrap().to_string_lossy().into_owned()
        })
        .collect();
    assert_eq!(names, ["Default", "Profile 2", "Profile 10", "Profile x"]);
}

#[test]
fn the_fingerprint_follows_the_sites_rows_and_nothing_else() {
    const SITES: [&str; 2] = ["qoder.com", "qoder.com.cn"];
    let home = tempfile::tempdir().unwrap();
    assert_eq!(fingerprint(home.path(), &SITES), None);
    let store = chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[plain("example.org", "x", "1", now())],
    );
    assert_eq!(
        fingerprint(home.path(), &SITES),
        None,
        "another site's session is none"
    );
    let connection = rusqlite::Connection::open(&store).unwrap();
    insert_chrome(&connection, &[plain("qoder.com", "a", "1", now())]);
    drop(connection);
    let first = fingerprint(home.path(), &SITES).unwrap();
    assert_eq!(fingerprint(home.path(), &SITES), Some(first));
    // The browser writes the store for other sites, as it does every few seconds.
    let connection = rusqlite::Connection::open(&store).unwrap();
    insert_chrome(
        &connection,
        &[plain("example.org", "y", &"2".repeat(5000), now())],
    );
    drop(connection);
    assert_eq!(
        fingerprint(home.path(), &SITES),
        Some(first),
        "other sites' rows change nothing"
    );
    let connection = rusqlite::Connection::open(&store).unwrap();
    insert_chrome(&connection, &[plain("qoder.com", "b", "2", now())]);
    drop(connection);
    let signed_in_again = fingerprint(home.path(), &SITES).unwrap();
    assert_ne!(signed_in_again, first, "a new session cookie");
    let profiles = firefox_profiles(home.path(), &["Profiles/a"]);
    firefox_store(&profiles[0], &[], false);
    assert_eq!(
        fingerprint(home.path(), &SITES),
        Some(signed_in_again),
        "an empty Firefox store adds nothing"
    );
}
