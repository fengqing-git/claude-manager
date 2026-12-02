use super::super::Vendor;
use super::server::{Reply, Server};
use super::*;
use crate::team::agent_quota::window::Failure;

#[tokio::test]
async fn refusals_are_denied_and_other_answers_failed() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    for (reply, expected) in [
        (Reply::Json(401, "{}", None), Failure::Denied),
        (Reply::Json(403, "{}", None), Failure::Denied),
        (Reply::Json(500, KIMI_BODY, None), Failure::Failed),
        (Reply::Json(404, KIMI_BODY, None), Failure::Failed),
        (Reply::Json(200, "not json", None), Failure::Failed),
        (Reply::Json(200, "[1,2]", None), Failure::Failed),
        (Reply::Json(200, r#"{"usages":{}}"#, None), Failure::Failed),
    ] {
        let server = Server::start(vec![reply]).await;
        let result = Vendor::Kimi.read(&place(home.path(), &server, &[])).await;
        assert_eq!(result.err(), Some(expected));
    }
    gemini_credential(home.path(), TOKEN, later() * 1000);
    let server = Server::start(vec![
        Reply::Json(403, "{}", None),
        Reply::Json(200, GEMINI_BODY, None),
    ])
    .await;
    let result = Vendor::Gemini.read(&place(home.path(), &server, &[])).await;
    assert_eq!(result.err(), Some(Failure::Denied));
    assert_eq!(
        server.connections(),
        1,
        "a refused project lookup asks nothing more"
    );
}

#[tokio::test]
async fn a_redirect_fails_and_its_target_is_never_contacted() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    let elsewhere = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    for location in [
        elsewhere
            .url()
            .join("coding/v1/usages")
            .unwrap()
            .to_string(),
        "/coding/v1/usages".to_owned(),
    ] {
        let server = Server::start(vec![
            Reply::Redirect(location),
            Reply::Json(200, KIMI_BODY, None),
        ])
        .await;
        let result = Vendor::Kimi.read(&place(home.path(), &server, &[])).await;
        assert_eq!(result.err(), Some(Failure::Failed));
        assert_eq!(
            server.connections(),
            1,
            "not even its own host is asked again"
        );
    }
    assert_eq!(elsewhere.connections(), 0);
}

#[tokio::test]
async fn a_body_over_the_cap_fails_and_one_under_it_is_read() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    for is_announced in [false, true] {
        let server = Server::start(vec![Reply::Large(300 * 1024, is_announced)]).await;
        let result = Vendor::Kimi.read(&place(home.path(), &server, &[])).await;
        assert_eq!(
            result.err(),
            Some(Failure::Failed),
            "announced: {is_announced}"
        );
        let server = Server::start(vec![Reply::Large(250 * 1024, is_announced)]).await;
        Vendor::Kimi
            .read(&place(home.path(), &server, &[]))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn an_expired_token_is_never_sent() {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let past = Timestamp::now().as_second() - 60;
    kimi_credential(home.path(), TOKEN, past);
    assert_eq!(
        Vendor::Kimi
            .read(&place(home.path(), &server, &[]))
            .await
            .err(),
        Some(Failure::Expired)
    );
    kimi_credential(home.path(), TOKEN, past * 1000);
    assert_eq!(
        Vendor::Kimi
            .read(&place(home.path(), &server, &[]))
            .await
            .err(),
        Some(Failure::Expired)
    );
    gemini_credential(home.path(), TOKEN, past * 1000);
    assert_eq!(
        Vendor::Gemini
            .read(&place(home.path(), &server, &[]))
            .await
            .err(),
        Some(Failure::Expired)
    );
    assert_eq!(server.connections(), 0);
}

#[tokio::test]
async fn no_credential_is_missing_without_a_request() {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    for vendor in [Vendor::Gemini, Vendor::Kimi, Vendor::Droid, Vendor::Qoder] {
        let result = vendor.read(&place(home.path(), &server, &[])).await;
        assert_eq!(result.err(), Some(Failure::Missing), "{vendor:?}");
    }
    write(
        home.path(),
        ".gemini/oauth_creds.json",
        r#"{"api_key":"not an oauth sign-in"}"#,
    );
    write(home.path(), ".factory/.env", "OTHER=1\n");
    write(
        home.path(),
        ".factory/settings.json",
        r#"{"FACTORY_API_KEY":"never-read"}"#,
    );
    for vendor in [Vendor::Gemini, Vendor::Droid] {
        let result = vendor.read(&place(home.path(), &server, &[])).await;
        assert_eq!(result.err(), Some(Failure::Missing), "{vendor:?}");
    }
    assert_eq!(server.connections(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_vendor_that_never_answers_fails() {
    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    let server = Server::start(vec![Reply::Silent]).await;
    let result = Vendor::Kimi.read(&place(home.path(), &server, &[])).await;
    assert_eq!(result.err(), Some(Failure::Failed));
}
