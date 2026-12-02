use cm_proto::TeamQuotaSource;
use jiff::Timestamp;

use super::super::cookies::fixtures::{
    Password, chrome_store, encrypt_cbc, firefox_profiles, firefox_store, plain, sealed,
};
use super::super::{Vendor, qoder};
use super::server::{Reply, Server};
use super::*;

fn kinds(snapshot: &crate::team::agent_quota::window::Snapshot) -> Vec<String> {
    snapshot
        .windows
        .iter()
        .map(|window| window.kind())
        .collect()
}

#[tokio::test]
async fn kimi_reads_its_windows_with_only_the_listed_headers() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    let server = Server::start(vec![Reply::Json(200, KIMI_BODY, Some(DATE))]).await;
    let snapshot = Vendor::Kimi
        .read(&place(home.path(), &server, &[]))
        .await
        .unwrap();
    assert_eq!(snapshot.source, TeamQuotaSource::Vendor);
    assert_eq!(
        snapshot.observed_at,
        "2026-11-10T08:00:00Z".parse::<Timestamp>().unwrap()
    );
    assert_eq!(kinds(&snapshot), ["five_hour", "seven_day"]);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.line, "GET /coding/v1/usages HTTP/1.1");
    assert_eq!(
        request.names(),
        ["accept", "authorization", "host", "user-agent"]
    );
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(request.header("accept"), Some("application/json"));
    assert_eq!(request.header("user-agent"), Some(user_agent().as_str()));
}

#[tokio::test]
async fn kimi_takes_its_own_home_first_then_the_legacy_folder() {
    let home = tempfile::tempdir().unwrap();
    let own = tempfile::tempdir().unwrap();
    write(
        home.path(),
        ".kimi/credentials/kimi-code.json",
        r#"{"access_token":"legacy","expires_at":4102444800000}"#,
    );
    write(
        own.path(),
        "credentials/kimi-code.json",
        r#"{"access_token":"own-home","expires_at":4102444800}"#,
    );
    let server = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    Vendor::Kimi
        .read(&place(home.path(), &server, &[]))
        .await
        .unwrap();
    let own_home = own.path().to_str().unwrap();
    Vendor::Kimi
        .read(&place(
            home.path(),
            &server,
            &[("KIMI_CODE_HOME", own_home)],
        ))
        .await
        .unwrap();
    let authorizations: Vec<String> = server
        .requests()
        .iter()
        .map(|request| request.header("authorization").unwrap().to_owned())
        .collect();
    assert_eq!(authorizations, ["Bearer legacy", "Bearer own-home"]);
}

#[tokio::test]
async fn gemini_asks_for_the_project_then_its_quota() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    gemini_credential(elsewhere.path(), TOKEN, later() * 1000);
    let server = Server::start(vec![
        Reply::Json(200, LOAD_BODY, None),
        Reply::Json(200, GEMINI_BODY, None),
    ])
    .await;
    let before = Timestamp::now();
    let gemini_home = elsewhere.path().to_str().unwrap();
    let place = place(home.path(), &server, &[("GEMINI_CLI_HOME", gemini_home)]);
    let snapshot = Vendor::Gemini.read(&place).await.unwrap();
    assert!(
        snapshot.observed_at >= before && snapshot.observed_at <= Timestamp::now(),
        "no Date: arrival"
    );
    assert_eq!(kinds(&snapshot), ["day_pro", "day_flash"]);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].line, "POST /v1internal:loadCodeAssist HTTP/1.1");
    assert_eq!(
        requests[0].body,
        br#"{"metadata":{"ideType":"GEMINI_CLI","pluginType":"GEMINI"}}"#
    );
    assert_eq!(
        requests[1].line,
        "POST /v1internal:retrieveUserQuota HTTP/1.1"
    );
    assert_eq!(requests[1].body, br#"{"project":"proj-123"}"#);
    for request in &requests {
        // reqwest's own `Accept: */*` and the transport's length come with every POST.
        assert_eq!(
            request.names(),
            [
                "accept",
                "authorization",
                "content-length",
                "content-type",
                "host",
                "user-agent"
            ]
        );
        assert_eq!(request.header("accept"), Some("*/*"));
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(request.header("content-type"), Some("application/json"));
        assert_eq!(request.header("user-agent"), Some(user_agent().as_str()));
    }
}

#[tokio::test]
async fn gemini_without_a_project_asks_with_an_empty_body() {
    let home = tempfile::tempdir().unwrap();
    gemini_credential(home.path(), TOKEN, later() * 1000);
    let server = Server::start(vec![
        Reply::Json(200, "{}", None),
        Reply::Json(200, GEMINI_BODY, None),
    ])
    .await;
    Vendor::Gemini
        .read(&place(home.path(), &server, &[]))
        .await
        .unwrap();
    assert_eq!(server.requests()[1].body, b"{}");
}

#[tokio::test]
async fn droid_takes_its_key_from_the_environment_before_its_env_file() {
    let home = tempfile::tempdir().unwrap();
    write(
        home.path(),
        ".factory/.env",
        "OTHER=1\nexport FACTORY_API_KEY=\"fk-file\"\n",
    );
    write(home.path(), ".factory/settings.json", "{not even json");
    let server = Server::start(vec![Reply::Json(200, DROID_BODY, Some(DATE))]).await;
    let snapshot = Vendor::Droid
        .read(&place(
            home.path(),
            &server,
            &[("FACTORY_API_KEY", "fk-env")],
        ))
        .await
        .unwrap();
    assert_eq!(kinds(&snapshot), ["five_hour", "seven_day"]);
    assert_eq!(
        snapshot.windows[0].resets_at,
        "2026-11-10T09:00:00Z".parse::<Timestamp>().ok(),
        "secondsRemaining counts from the answer's time"
    );
    Vendor::Droid
        .read(&place(home.path(), &server, &[]))
        .await
        .unwrap();
    let requests = server.requests();
    assert_eq!(requests[0].line, "GET /api/billing/limits HTTP/1.1");
    assert_eq!(
        requests[0].names(),
        ["accept", "authorization", "host", "user-agent"]
    );
    assert_eq!(requests[0].header("authorization"), Some("Bearer fk-env"));
    assert_eq!(requests[1].header("authorization"), Some("Bearer fk-file"));
}

#[tokio::test]
async fn qoder_sends_the_browser_session_to_the_site_it_came_from() {
    let home = tempfile::tempdir().unwrap();
    let now = Timestamp::now().as_second();
    let profiles = firefox_profiles(home.path(), &["Profiles/a"]);
    firefox_store(
        &profiles[0],
        &[
            plain(".qoder.com", "sid", "cookie-SECRET", now),
            plain("qoder.com", "lang", "en", now),
        ],
        false,
    );
    let server = Server::start(vec![Reply::Json(200, QODER_BODY, None)]).await;
    let snapshot = Vendor::Qoder
        .read(&place(home.path(), &server, &[]))
        .await
        .unwrap();
    assert_eq!(kinds(&snapshot), ["credits"]);
    let request = &server.requests()[0];
    assert_eq!(
        request.line,
        "GET /api/v2/me/usages/big_model_credits HTTP/1.1"
    );
    assert_eq!(
        request.names(),
        [
            "accept",
            "cookie",
            "host",
            "origin",
            "referer",
            "user-agent"
        ]
    );
    assert_eq!(request.header("cookie"), Some("sid=cookie-SECRET; lang=en"));
    assert_eq!(request.header("origin"), Some("https://qoder.com"));
    assert_eq!(request.header("referer"), Some("https://qoder.com/"));
    assert_eq!(request.header("accept"), Some("application/json"));

    let china = tempfile::tempdir().unwrap();
    let (unlock, asked) = Password::new("safe");
    let blob = encrypt_cbc("cn-session", "safe", None);
    chrome_store(
        china.path(),
        "Chrome",
        "Default",
        23,
        &[sealed("qoder.com.cn", "sid", blob, now)],
    );
    qoder::read(&place(china.path(), &server, &[]), Box::new(unlock))
        .await
        .unwrap();
    let request = &server.requests()[1];
    assert_eq!(request.header("cookie"), Some("sid=cn-session"));
    assert_eq!(request.header("origin"), Some("https://qoder.com.cn"));
    assert_eq!(request.header("referer"), Some("https://qoder.com.cn/"));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_agents_own_proxy_carries_the_request() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    let target = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let proxy = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let proxy_url = proxy.url().to_string();
    let place = place(home.path(), &target, &[("https_proxy", &proxy_url)]);
    Vendor::Kimi.read(&place).await.unwrap();
    assert_eq!(target.connections(), 0);
    let request = &proxy.requests()[0];
    assert_eq!(
        request.line,
        format!("GET {}coding/v1/usages HTTP/1.1", target.url()),
        "through the proxy"
    );
    let bypass = super::place(
        home.path(),
        &target,
        &[("HTTPS_PROXY", &proxy_url), ("NO_PROXY", "127.0.0.1")],
    );
    Vendor::Kimi.read(&bypass).await.unwrap();
    assert_eq!(target.connections(), 1, "NO_PROXY is the agent's too");
    assert_eq!(proxy.connections(), 1);
}
