//! Values a browser encrypted: decrypted with the chosen browser's key only.

use super::*;

#[test]
fn macos_values_decrypt_with_the_chosen_browsers_key_asked_once() {
    let home = tempfile::tempdir().unwrap();
    let at = now() - 60;
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        24,
        &[sealed(
            ".qoder.com",
            "sid",
            encrypt_cbc("older", "safe", Some(".qoder.com")),
            at - 500,
        )],
    );
    chrome_store(
        home.path(),
        "Chrome",
        "Profile 1",
        24,
        &[
            sealed(
                ".qoder.com",
                "sid",
                encrypt_cbc("newer", "safe", Some(".qoder.com")),
                at,
            ),
            plain(".qoder.com", "lang", "en", at),
        ],
    );
    chrome_store(home.path(), "Microsoft Edge", "Default", 23, &[]);
    let (unlock, asked) = Password::new("safe");
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "sid=newer; lang=en".to_owned()))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn windows_values_decrypt_with_the_local_state_key() {
    let home = tempfile::tempdir().unwrap();
    let key: [u8; 32] = std::array::from_fn(|at| u8::try_from(at * 7).unwrap());
    Dpapi::local_state(home.path(), "Microsoft Edge", &key);
    chrome_store(
        home.path(),
        "Microsoft Edge",
        "Default",
        24,
        &[sealed(
            "qoder.com",
            "sid",
            encrypt_gcm("gcm-session", &key, Some("qoder.com"), b"v10"),
            now(),
        )],
    );
    let asked = Arc::new(AtomicUsize::new(0));
    let unlock = Dpapi {
        asked: asked.clone(),
    };
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "sid=gcm-session".to_owned()))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn an_unreadable_profile_gives_way_to_the_next() {
    let home = tempfile::tempdir().unwrap();
    let key = [3_u8; 32];
    let v20 = encrypt_gcm("app-bound", &key, None, b"v20");
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        23,
        &[sealed("qoder.com", "sid", v20, now())],
    );
    chrome_store(
        home.path(),
        "Chrome",
        "Profile 1",
        23,
        &[sealed(
            "qoder.com",
            "sid",
            encrypt_cbc("chrome", "safe", None),
            now() - 10,
        )],
    );
    chrome_store(
        home.path(),
        "Chrome",
        "Profile 2",
        23,
        &[sealed(
            "qoder.com",
            "sid",
            encrypt_cbc("chrome-2", "safe", None),
            now() - 20,
        )],
    );
    let profiles = firefox_profiles(home.path(), &["Profiles/a"]);
    firefox_store(
        &profiles[0],
        &[plain("qoder.com", "sid", "firefox", now() - 30)],
        false,
    );
    let (unlock, asked) = refuse();
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "sid=firefox".to_owned())),
        "v20 is skipped unasked; a refused key leaves the browser's profiles out"
    );
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "Chrome asked once, not per profile"
    );
    let (unlock, _) = Password::new("wrong");
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "sid=firefox".to_owned()))
    );
}

#[test]
fn the_meta_version_may_be_text_or_a_number() {
    let home = tempfile::tempdir().unwrap();
    let store = chrome_store(home.path(), "Chrome", "Default", 24, &[]);
    let connection = rusqlite::Connection::open(&store).unwrap();
    connection
        .execute("UPDATE meta SET value = 24 WHERE key = 'version'", [])
        .unwrap();
    insert_chrome(
        &connection,
        &[sealed(
            "qoder.com",
            "sid",
            encrypt_cbc("v24", "pw", Some("qoder.com")),
            now(),
        )],
    );
    drop(connection);
    let (unlock, _) = Password::new("pw");
    assert_eq!(
        header(session(home.path(), &SITES, &unlock)),
        Some((0, "sid=v24".to_owned()))
    );
}
