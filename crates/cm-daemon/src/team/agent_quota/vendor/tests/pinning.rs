use cm_proto::HostAgentKind;
use reqwest::header::HeaderMap;
use url::Url;

use super::super::http::{self, Request, is_pinned};
use super::super::{Place, Vendor};
use super::server::{Reply, Server};
use super::*;
use crate::team::agent_quota::window::{Failure, Fingerprint};

#[test]
fn kinds_name_their_vendor() {
    assert_eq!(
        Vendor::of(HostAgentKind::Gemini, None),
        Some(Vendor::Gemini)
    );
    assert_eq!(
        Vendor::of(HostAgentKind::Cli, Some("kimi")),
        Some(Vendor::Kimi)
    );
    assert_eq!(
        Vendor::of(HostAgentKind::Cli, Some("droid")),
        Some(Vendor::Droid)
    );
    assert_eq!(
        Vendor::of(HostAgentKind::Cli, Some("qoder")),
        Some(Vendor::Qoder)
    );
    assert_eq!(Vendor::of(HostAgentKind::Cli, Some("opencode")), None);
    assert_eq!(Vendor::of(HostAgentKind::Cli, None), None);
    assert_eq!(Vendor::of(HostAgentKind::Codex, None), None);
    assert_eq!(Vendor::of(HostAgentKind::Antigravity, None), None);
    assert_eq!(Vendor::Gemini.hosts(), ["cloudcode-pa.googleapis.com"]);
    assert_eq!(Vendor::Kimi.hosts(), ["api.kimi.com"]);
    assert_eq!(Vendor::Droid.hosts(), ["api.factory.ai"]);
    assert_eq!(Vendor::Qoder.hosts(), ["qoder.com", "qoder.com.cn"]);
}

#[test]
fn only_https_to_the_vendors_own_hosts_is_permitted() {
    let hosts = Vendor::Qoder.hosts();
    let pinned = |text: &str| is_pinned(&Url::parse(text).unwrap(), hosts);
    assert!(pinned(
        "https://qoder.com/api/v2/me/usages/big_model_credits"
    ));
    assert!(pinned("https://qoder.com.cn/api"));
    assert!(
        pinned("https://qoder.com:443/api"),
        "the default port is no port"
    );
    for refused in [
        "http://qoder.com/api",
        "https://evil.qoder.com/api",
        "https://qoder.com.evil.net/api",
        "https://evilqoder.com/api",
        "https://qoder.com:8443/api",
        "https://user@qoder.com/api",
        "https://user:pw@qoder.com/api",
        "https://127.0.0.1/api",
        "ftp://qoder.com/api",
    ] {
        assert!(!pinned(refused), "{refused}");
    }
    assert!(!is_pinned(
        &Url::parse("https://api.kimi.com/").unwrap(),
        Vendor::Droid.hosts()
    ));
}

#[tokio::test]
async fn a_url_that_is_not_the_vendors_is_refused_before_connecting() {
    let server = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let home = tempfile::tempdir().unwrap();
    let without_stand_in = Place::new(home.path().to_path_buf(), Vec::new());
    let mut https = server.url();
    https.set_scheme("https").unwrap();
    for url in [server.url().join("coding/v1/usages").unwrap(), https] {
        let result = http::send(
            Vendor::Kimi,
            &without_stand_in,
            Request::get(url, HeaderMap::new()),
        )
        .await;
        assert_eq!(result.err(), Some(Failure::Failed));
    }
    let other = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let stand_in_elsewhere = place(home.path(), &other, &[]);
    let result = http::send(
        Vendor::Kimi,
        &stand_in_elsewhere,
        Request::get(server.url(), HeaderMap::new()),
    )
    .await;
    assert_eq!(
        result.err(),
        Some(Failure::Failed),
        "only the stand-in's own origin"
    );
    assert_eq!(server.connections(), 0);
    assert_eq!(other.connections(), 0);
}

#[test]
fn file_fingerprints_follow_the_credential_and_none_without_one() {
    let home = tempfile::tempdir().unwrap();
    let place = Place::new(home.path().to_path_buf(), Vec::new());
    for vendor in [Vendor::Gemini, Vendor::Kimi, Vendor::Droid, Vendor::Qoder] {
        assert_eq!(vendor.fingerprint(&place), None, "{vendor:?}");
    }
    gemini_credential(home.path(), "one", later() * 1000);
    let gemini = Vendor::Gemini.fingerprint(&place).unwrap();
    gemini_credential(home.path(), "another-account", later() * 1000);
    assert_ne!(Vendor::Gemini.fingerprint(&place), Some(gemini));

    write(home.path(), ".kimi/credentials/kimi-code.json", "{}");
    let legacy = Vendor::Kimi.fingerprint(&place).unwrap();
    kimi_credential(home.path(), "current", later());
    let current = Vendor::Kimi.fingerprint(&place).unwrap();
    assert_ne!(
        current, legacy,
        "~/.kimi-code comes before the legacy folder"
    );
    assert_eq!(
        current,
        Fingerprint::of_file(&home.path().join(".kimi-code/credentials/kimi-code.json")).unwrap()
    );
}

#[test]
fn droids_fingerprint_is_its_keys_whichever_holds_it() {
    let home = tempfile::tempdir().unwrap();
    write(home.path(), ".factory/.env", "FACTORY_API_KEY=fk-same\n");
    let from_file = Vendor::Droid
        .fingerprint(&Place::new(home.path().to_path_buf(), Vec::new()))
        .unwrap();
    let env = vec![("FACTORY_API_KEY".to_owned(), "fk-same".to_owned())];
    let from_env = Vendor::Droid
        .fingerprint(&Place::new(home.path().to_path_buf(), env))
        .unwrap();
    assert_eq!(from_file, from_env);
    assert_eq!(from_env, Fingerprint::of(b"fk-same"));
    let other = vec![("FACTORY_API_KEY".to_owned(), "fk-other".to_owned())];
    assert_ne!(
        Vendor::Droid.fingerprint(&Place::new(home.path().to_path_buf(), other)),
        Some(from_env)
    );
}

#[test]
fn a_places_debug_names_variables_without_their_values() {
    let place = Place::new(
        "/home/someone".into(),
        vec![("FACTORY_API_KEY".to_owned(), TOKEN.to_owned())],
    );
    let shown = format!("{place:?}");
    assert!(shown.contains("FACTORY_API_KEY"));
    assert!(!shown.contains(TOKEN));
}
