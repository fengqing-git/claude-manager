//! Browser profiles made for tests in a temporary home folder: Chromium `Cookies` databases,
//! Firefox `cookies.sqlite` with `profiles.ini`, and stand-ins for the keychain and DPAPI.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::{Connection, params};
use zeroize::Zeroizing;

use super::chromium::{self, Chromium, chrome_time};
pub(in crate::team::agent_quota::vendor) use super::crypto::tests::{encrypt_cbc, encrypt_gcm};
use super::crypto::{self, MAC_ITERATIONS};
use super::unlock::{CookieKey, Unlock};

/// A cookie as a browser keeps it; times in Unix seconds, 0 expiry for a session cookie.
pub(in crate::team::agent_quota::vendor) struct Cookie<'a> {
    pub(in crate::team::agent_quota::vendor) host: &'a str,
    pub(in crate::team::agent_quota::vendor) name: &'a str,
    pub(in crate::team::agent_quota::vendor) value: &'a str,
    pub(in crate::team::agent_quota::vendor) encrypted: Vec<u8>,
    pub(in crate::team::agent_quota::vendor) expires: i64,
    pub(in crate::team::agent_quota::vendor) last_access: i64,
}

/// A plain cookie for `host`, live for a day from now, last used at `last_access`.
pub(in crate::team::agent_quota::vendor) fn plain<'a>(
    host: &'a str,
    name: &'a str,
    value: &'a str,
    last_access: i64,
) -> Cookie<'a> {
    Cookie {
        host,
        name,
        value,
        encrypted: Vec::new(),
        expires: jiff::Timestamp::now().as_second() + 86_400,
        last_access,
    }
}

/// The same with its value encrypted as `blob`.
pub(in crate::team::agent_quota::vendor) fn sealed<'a>(
    host: &'a str,
    name: &'a str,
    blob: Vec<u8>,
    last_access: i64,
) -> Cookie<'a> {
    Cookie {
        encrypted: blob,
        ..plain(host, name, "", last_access)
    }
}

fn browser(home: &Path, name: &str) -> Chromium {
    chromium::browsers(home)
        .into_iter()
        .find(|browser| browser.name == name)
        .unwrap()
}

/// `<user data>/<profile>/Cookies` (`Network/Cookies` on Windows) of the browser named `name`.
pub(in crate::team::agent_quota::vendor) fn chrome_store(
    home: &Path,
    name: &str,
    profile: &str,
    meta_version: i64,
    cookies: &[Cookie<'_>],
) -> PathBuf {
    let folder = browser(home, name).user_data.join(profile);
    let path = if cfg!(windows) {
        folder.join("Network").join("Cookies")
    } else {
        folder.join("Cookies")
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(&path).unwrap();
    create_chrome_tables(&connection, meta_version);
    insert_chrome(&connection, cookies);
    path
}

pub(in crate::team::agent_quota::vendor) fn create_chrome_tables(
    connection: &Connection,
    meta_version: i64,
) {
    connection
        .execute_batch(
            "CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
             CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL,
                 top_frame_site_key TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, value TEXT NOT NULL,
                 encrypted_value BLOB NOT NULL DEFAULT '', path TEXT NOT NULL DEFAULT '/',
                 expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL DEFAULT 1,
                 last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL DEFAULT 1);",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO meta(key, value) VALUES ('version', ?1)",
            [meta_version.to_string()],
        )
        .unwrap();
}

pub(in crate::team::agent_quota::vendor) fn insert_chrome(
    connection: &Connection,
    cookies: &[Cookie<'_>],
) {
    for cookie in cookies {
        let expires = if cookie.expires == 0 {
            0
        } else {
            chrome_time(cookie.expires)
        };
        connection
            .execute(
                "INSERT INTO cookies(creation_utc, host_key, name, value, encrypted_value, expires_utc, last_access_utc)
                 VALUES (0, ?1, ?2, ?3, ?4, ?5, ?6)",
                params![cookie.host, cookie.name, cookie.value, cookie.encrypted, expires, chrome_time(cookie.last_access)],
            )
            .unwrap();
    }
}

/// `profiles.ini` naming `profiles` (relative to Firefox's folder), each folder made.
pub(in crate::team::agent_quota::vendor) fn firefox_profiles(
    home: &Path,
    profiles: &[&str],
) -> Vec<PathBuf> {
    let root = if cfg!(windows) {
        home.join("AppData")
            .join("Roaming")
            .join("Mozilla")
            .join("Firefox")
    } else {
        home.join("Library")
            .join("Application Support")
            .join("Firefox")
    };
    let mut ini = String::from("[General]\nStartWithLastProfile=1\n\n");
    let mut folders = Vec::new();
    for (index, profile) in profiles.iter().enumerate() {
        ini.push_str(&format!(
            "[Profile{index}]\nName=p{index}\nIsRelative=1\nPath={profile}\n\n"
        ));
        let folder = root.join(profile);
        std::fs::create_dir_all(&folder).unwrap();
        folders.push(folder);
    }
    std::fs::write(root.join("profiles.ini"), ini).unwrap();
    folders
}

/// `cookies.sqlite` in a profile folder; `expiry_in_milliseconds` as newer Firefox writes it.
pub(in crate::team::agent_quota::vendor) fn firefox_store(
    profile: &Path,
    cookies: &[Cookie<'_>],
    expiry_in_milliseconds: bool,
) -> PathBuf {
    let path = profile.join("cookies.sqlite");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE moz_cookies(id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '',
                 name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER,
                 creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER);",
        )
        .unwrap();
    for cookie in cookies {
        let expiry = if expiry_in_milliseconds {
            cookie.expires * 1000
        } else {
            cookie.expires
        };
        connection
            .execute(
                "INSERT INTO moz_cookies(name, value, host, path, expiry, lastAccessed) VALUES (?1, ?2, ?3, '/', ?4, ?5)",
                params![cookie.name, cookie.value, cookie.host, expiry, cookie.last_access * 1_000_000],
            )
            .unwrap();
    }
    path
}

/// The keychain's stand-in: every browser's "Safe Storage" password is `password`.
pub(in crate::team::agent_quota::vendor) struct Password {
    pub(in crate::team::agent_quota::vendor) password: &'static str,
    pub(in crate::team::agent_quota::vendor) asked: Arc<AtomicUsize>,
}

impl Password {
    pub(in crate::team::agent_quota::vendor) fn new(
        password: &'static str,
    ) -> (Self, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        (
            Self {
                password,
                asked: asked.clone(),
            },
            asked,
        )
    }
}

impl Unlock for Password {
    fn key(&self, _browser: &Chromium) -> Option<CookieKey> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Some(CookieKey::Cbc(crypto::cbc_key(
            self.password.as_bytes(),
            MAC_ITERATIONS,
        )))
    }
}

/// DPAPI's stand-in: unwraps `Local State`'s key by flipping every bit.
pub(in crate::team::agent_quota::vendor) struct Dpapi {
    pub(in crate::team::agent_quota::vendor) asked: Arc<AtomicUsize>,
}

impl Dpapi {
    /// Writes the browser's `Local State` holding `key`, wrapped.
    pub(in crate::team::agent_quota::vendor) fn local_state(
        home: &Path,
        name: &str,
        key: &[u8; 32],
    ) {
        use base64::Engine as _;

        let user_data = browser(home, name).user_data;
        std::fs::create_dir_all(&user_data).unwrap();
        let wrapped: Vec<u8> = b"DPAPI"
            .iter()
            .copied()
            .chain(key.iter().map(|byte| !byte))
            .collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(wrapped);
        let state =
            format!(r#"{{"browser":{{"x":1}},"os_crypt":{{"encrypted_key":"{encoded}"}}}}"#);
        std::fs::write(user_data.join("Local State"), state).unwrap();
    }
}

impl Unlock for Dpapi {
    fn key(&self, browser: &Chromium) -> Option<CookieKey> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let state = std::fs::read(browser.user_data.join("Local State")).ok()?;
        let wrapped = crypto::wrapped_key(&state)?;
        let key: [u8; 32] = std::array::from_fn(|at| !wrapped.get(at).copied().unwrap_or(0));
        (wrapped.len() == 32).then(|| CookieKey::Gcm(Zeroizing::new(key)))
    }
}

/// Refuses every key, counting the asks.
pub(in crate::team::agent_quota::vendor) struct Refuse {
    pub(in crate::team::agent_quota::vendor) asked: Arc<AtomicUsize>,
}

impl Unlock for Refuse {
    fn key(&self, _browser: &Chromium) -> Option<CookieKey> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        None
    }
}
