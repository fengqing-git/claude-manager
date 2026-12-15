//! The developer's profile against answers recorded from a test store (`fixtures/*.json`): what is
//! read, what is sent, and what never leaves this computer.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use async_trait::async_trait;
use cm_proto::{ErrorCode, PublisherTier, SetDeveloperAvatar};
use image::ImageFormat;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::Refusal;
use crate::avatar::picture::tests_support::{encoded, photo_pixels, png_with_size};

const ANSWER_ME: &str = include_str!("fixtures/me.json");
const ANSWER_ME_AVATAR: &str = include_str!("fixtures/me-avatar.json");
const ANSWER_ME_SUSPENDED: &str = include_str!("fixtures/me-suspended.json");
const PATCHED: &str = include_str!("fixtures/profile.json");
const PATCHED_REMOVED: &str = include_str!("fixtures/profile-removed.json");
const AVATAR_SET: &str = include_str!("fixtures/avatar.json");
const AVATAR_REMOVED: &str = include_str!("fixtures/avatar-removed.json");
const REFUSED_LINK: &str = include_str!("fixtures/refusal-link.json");
const REFUSED_AVATAR: &str = include_str!("fixtures/refusal-avatar.json");
const REFUSED_SUSPENDED: &str = include_str!("fixtures/refusal-suspended.json");
const REFUSED_NOT_DEVELOPER: &str = include_str!("fixtures/refusal-not-developer.json");
const REFUSED_RATE: &str = include_str!("fixtures/refusal-rate.json");

/// Answers each request with the next answer, and keeps what was asked.
struct Store {
    answers: Mutex<Vec<Result<Value, Refusal>>>,
    asked: Mutex<Vec<Request>>,
}

impl Store {
    fn answering(answers: Vec<Result<Value, Refusal>>) -> Self {
        Self {
            answers: Mutex::new(answers),
            asked: Mutex::new(Vec::new()),
        }
    }

    /// A store that must not be asked anything.
    fn untouched() -> Self {
        Self::answering(Vec::new())
    }

    fn asked(&self) -> Vec<Request> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl StoreApi for Store {
    async fn send(&self, request: Request) -> Result<Value, Refusal> {
        let mut answers = self.answers.lock().unwrap();
        self.asked.lock().unwrap().push(request.clone());
        assert!(!answers.is_empty(), "{request:?} should not have been sent");
        answers.remove(0)
    }
}

fn answer(fixture: &str) -> Value {
    serde_json::from_str(fixture).unwrap()
}

/// A refusal as the store gave it, read the way every request reads one.
fn refused(fixture: &str) -> Refusal {
    let captured = answer(fixture);
    let status = u16::try_from(captured["status"].as_u64().unwrap()).unwrap();
    Refusal::answered(status, captured["body"].to_string().as_bytes())
}

fn profile_in(fixture: &Value) -> DeveloperProfile {
    let text = |key: &str| fixture[key].as_str().map(str::to_owned);
    DeveloperProfile {
        website: text("website"),
        support: text("support"),
        privacy: text("privacy"),
        avatar: text("avatar"),
    }
}

/// A picture written into `folder`, and its path as the open panel gives it.
fn written(folder: &Path, name: &str, bytes: &[u8]) -> String {
    let path: PathBuf = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn links_are_checked_as_the_store_checks_them() {
    for (given, kept) in [
        (
            "https://mori-lab.example.com",
            "https://mori-lab.example.com/",
        ),
        (
            "https://Mori-Lab.Example.com/help?topic=quota#top",
            "https://mori-lab.example.com/help?topic=quota#top",
        ),
        (
            "https://mori-lab.example.com:8443/privacy",
            "https://mori-lab.example.com:8443/privacy",
        ),
    ] {
        assert_eq!(link("website", given).unwrap(), kept, "{given}");
    }
    let long = format!(
        "https://example.com/{}",
        "a".repeat(MAX_DEVELOPER_LINK_CHARS)
    );
    // Short enough as typed, too long once written the standard way.
    let swelling = format!("https://example.com/{}", "é".repeat(200));
    for given in [
        "http://mori-lab.example.com/",
        "ftp://mori-lab.example.com/",
        "javascript:alert(1)",
        "mori-lab.example.com",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://localhost/",
        "https://dev.localhost/",
        "https://intranet/",
        "https://example.com./",
        "https://me@example.com/",
        "https://me:secret@example.com/",
        "https://example.com/a b",
        "https://example.com/\u{200b}",
        "https://example.com/\u{202e}",
        long.as_str(),
        swelling.as_str(),
    ] {
        let error = link("support", given).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{given}");
        assert_eq!(error.param("field"), Some("support"), "{given}");
    }
}

#[test]
fn an_empty_link_comes_off() {
    assert_eq!(change("privacy", "  ").unwrap(), LinkChange::Remove);
    assert_eq!(
        change("privacy", " https://mori-lab.example.com/privacy ").unwrap(),
        LinkChange::Set("https://mori-lab.example.com/privacy".into())
    );
}

#[tokio::test]
async fn the_profile_is_read_from_the_developer() {
    let me = answer(ANSWER_ME);
    let store = Store::answering(vec![Ok(me.clone())]);
    let state = profile(&store).await.unwrap();
    assert_eq!(store.asked(), [Request::Get(ME.into())]);
    assert_eq!(state.developer.id, me["id"].as_str().unwrap());
    assert_eq!(state.developer.name, "Mori Lab");
    assert_eq!(state.developer.tier, PublisherTier::Partner);
    assert!(!state.developer.suspended);
    assert_eq!(
        state.profile,
        DeveloperProfile {
            website: Some("https://mori-lab.example.com/".into()),
            ..DeveloperProfile::default()
        }
    );

    let me = answer(ANSWER_ME_AVATAR);
    let state = profile(&Store::answering(vec![Ok(me.clone())]))
        .await
        .unwrap();
    assert_eq!(state.profile, profile_in(&me["profile"]));
    let avatar = state.profile.avatar.unwrap();
    assert!(avatar.starts_with(&format!(
        "/v1/store/publishers/{}/avatar/",
        me["id"].as_str().unwrap()
    )));

    let suspended = profile(&Store::answering(vec![Ok(answer(ANSWER_ME_SUSPENDED))]))
        .await
        .unwrap();
    assert!(suspended.developer.suspended);
    assert_eq!(suspended.developer.name, "小島工坊");
}

#[tokio::test]
async fn only_the_developers_own_picture_and_https_links_are_shown() {
    let mut me = answer(ANSWER_ME_AVATAR);
    let own = me["profile"]["avatar"].as_str().unwrap().to_owned();
    let elsewhere = [
        own.replace(
            me["id"].as_str().unwrap(),
            "0f8e7d6c-5b4a-4392-8170-6f5e4d3c2b1a",
        ),
        "https://images.example.com/mori.png".to_owned(),
        format!("{own}/../../../me"),
    ];
    for avatar in elsewhere {
        me["profile"]["avatar"] = json!(avatar);
        let state = profile(&Store::answering(vec![Ok(me.clone())]))
            .await
            .unwrap();
        assert_eq!(state.profile.avatar, None, "{avatar}");
    }
    me["profile"]["website"] = json!("http://mori-lab.example.com/");
    me["profile"]["support"] = json!("javascript:alert(1)");
    let state = profile(&Store::answering(vec![Ok(me)])).await.unwrap();
    assert_eq!((state.profile.website, state.profile.support), (None, None));
}

#[tokio::test]
async fn links_are_checked_then_sent() {
    let patched = answer(PATCHED);
    let store = Store::answering(vec![Ok(patched.clone())]);
    let profile = update(
        &store,
        UpdateDeveloperProfile {
            website: Some(" https://Mori-Lab.example.com/plugins ".into()),
            support: Some("https://mori-lab.example.com/help".into()),
            privacy: Some("https://mori-lab.example.com/privacy".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        store.asked(),
        [Request::Patch(
            PROFILE.into(),
            json!({
                "website": "https://mori-lab.example.com/plugins",
                "support": "https://mori-lab.example.com/help",
                "privacy": "https://mori-lab.example.com/privacy",
            })
        )]
    );
    assert_eq!(profile, profile_in(&patched));
    assert_eq!(
        profile.website.as_deref(),
        Some("https://mori-lab.example.com/plugins")
    );

    let removed = answer(PATCHED_REMOVED);
    let store = Store::answering(vec![Ok(removed.clone())]);
    let profile = update(
        &store,
        UpdateDeveloperProfile {
            support: Some(String::new()),
            ..UpdateDeveloperProfile::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        store.asked(),
        [Request::Patch(PROFILE.into(), json!({"support": null}))]
    );
    assert_eq!(profile.support, None);
    assert_eq!(profile, profile_in(&removed));
}

#[tokio::test]
async fn a_link_the_store_would_refuse_is_never_sent() {
    for (field, params) in [
        (
            "website",
            UpdateDeveloperProfile {
                website: Some("http://mori-lab.example.com/".into()),
                support: Some("https://mori-lab.example.com/help".into()),
                ..UpdateDeveloperProfile::default()
            },
        ),
        (
            "support",
            UpdateDeveloperProfile {
                support: Some("https://192.168.1.20/help".into()),
                ..UpdateDeveloperProfile::default()
            },
        ),
        (
            "privacy",
            UpdateDeveloperProfile {
                website: Some("https://mori-lab.example.com/".into()),
                privacy: Some("https://me:secret@mori-lab.example.com/privacy".into()),
                ..UpdateDeveloperProfile::default()
            },
        ),
    ] {
        let store = Store::untouched();
        let error = update(&store, params).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("field"), Some(field));
        assert!(store.asked().is_empty(), "{field}");
    }
}

#[tokio::test]
async fn pictures_the_store_takes_are_read_and_sent() {
    let folder = tempfile::tempdir().unwrap();
    let pixels = photo_pixels(40, 30);
    let largest = {
        let mut png = encoded(&pixels, ImageFormat::Png);
        png.resize(usize::try_from(MAX_DEVELOPER_AVATAR_BYTES).unwrap(), 0);
        png
    };
    for (name, bytes, content_type) in [
        ("mori.png", encoded(&pixels, ImageFormat::Png), "image/png"),
        (
            "mori.jpg",
            encoded(&pixels, ImageFormat::Jpeg),
            "image/jpeg",
        ),
        (
            "mori.webp",
            encoded(&pixels, ImageFormat::WebP),
            "image/webp",
        ),
        // Named for another kind: what it is counts.
        ("mori.jpeg", encoded(&pixels, ImageFormat::Png), "image/png"),
        ("largest.png", largest, "image/png"),
        ("square.png", png_with_size(8192, 8192), "image/png"),
    ] {
        let file = written(folder.path(), name, &bytes);
        let store = Store::answering(vec![Ok(answer(AVATAR_SET))]);
        let profile = set_avatar(&store, &file).await.unwrap();
        assert_eq!(
            store.asked(),
            [Request::PutBytes {
                path: AVATAR.into(),
                bytes,
                content_type,
            }],
            "{name}"
        );
        assert_eq!(profile, profile_in(&answer(AVATAR_SET)), "{name}");
        assert!(profile.avatar.is_some());
    }
}

#[tokio::test]
async fn a_picture_the_store_would_refuse_is_never_sent() {
    let folder = tempfile::tempdir().unwrap();
    let pixels = photo_pixels(40, 30);
    let too_large = {
        let mut png = encoded(&pixels, ImageFormat::Png);
        png.resize(usize::try_from(MAX_DEVELOPER_AVATAR_BYTES).unwrap() + 1, 0);
        png
    };
    let cases = [
        ("huge.png", too_large, "tooLarge"),
        (
            "moving.gif",
            encoded(&pixels, ImageFormat::Gif),
            "notPicture",
        ),
        ("notes.png", b"notes, not a picture".to_vec(), "notPicture"),
        ("cut.png", b"\x89PNG\r\n\x1a\n".to_vec(), "notPicture"),
        ("empty.png", Vec::new(), "notPicture"),
        ("flat.png", png_with_size(0, 10), "notPicture"),
        ("wide.png", png_with_size(8193, 10), "tooWide"),
        ("tall.png", png_with_size(10, 100_000), "tooWide"),
    ];
    for (name, bytes, reason) in cases {
        let file = written(folder.path(), name, &bytes);
        let store = Store::untouched();
        let error = set_avatar(&store, &file).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid, "{name}");
        assert_eq!(error.param("reason"), Some(reason), "{name}");
        assert!(store.asked().is_empty(), "{name}");
    }

    let missing = folder.path().join("gone.png");
    let missing = missing.to_str().unwrap();
    for (file, code) in [
        (missing, ErrorCode::NotFound),
        (folder.path().to_str().unwrap(), ErrorCode::NotFound),
        ("mori.png", ErrorCode::InvalidRequest),
        ("", ErrorCode::InvalidRequest),
    ] {
        let store = Store::untouched();
        let error = set_avatar(&store, file).await.unwrap_err();
        assert_eq!(error.code, code, "{file}");
        assert!(store.asked().is_empty(), "{file}");
    }
    let error = set_avatar(&Store::untouched(), missing).await.unwrap_err();
    assert_eq!(error.param("what"), Some("file"));
}

#[tokio::test]
async fn a_removed_picture_comes_off() {
    let store = Store::answering(vec![Ok(answer(AVATAR_REMOVED))]);
    let profile = remove_avatar(&store).await.unwrap();
    assert_eq!(store.asked(), [Request::Delete(AVATAR.into())]);
    assert_eq!(profile.avatar, None);
    assert_eq!(profile, profile_in(&answer(AVATAR_REMOVED)));
}

#[tokio::test]
async fn the_stores_refusals_are_passed_on() {
    let error = update(
        &Store::answering(vec![Err(refused(REFUSED_LINK))]),
        UpdateDeveloperProfile {
            website: Some("https://mori-lab.example.com/".into()),
            ..UpdateDeveloperProfile::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert_eq!(error.param("field"), Some("website"));

    let folder = tempfile::tempdir().unwrap();
    let file = written(
        folder.path(),
        "mori.png",
        &encoded(&photo_pixels(4, 4), ImageFormat::Png),
    );
    let error = set_avatar(&Store::answering(vec![Err(refused(REFUSED_AVATAR))]), &file)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::AvatarInvalid);

    let error = remove_avatar(&Store::answering(vec![Err(refused(REFUSED_SUSPENDED))]))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::DeveloperSuspended);

    let error = profile(&Store::answering(vec![Err(refused(REFUSED_NOT_DEVELOPER))]))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotDeveloper);

    let rate = refused(REFUSED_RATE);
    let wait = rate.param("retryAfter").unwrap().to_owned();
    let error = update(
        &Store::answering(vec![Err(rate)]),
        UpdateDeveloperProfile::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::RateLimited);
    assert_eq!(error.param("retryAfter"), Some(wait.as_str()));
}

#[test]
fn a_picture_is_named_by_its_path_only() {
    let params: SetDeveloperAvatar =
        serde_json::from_value(json!({"file": "/Users/me/Pictures/mori.png"})).unwrap();
    assert_eq!(params.file, "/Users/me/Pictures/mori.png");
    assert!(
        serde_json::from_value::<SetDeveloperAvatar>(json!({"file": "/a.png", "bytes": "AAAA"}))
            .is_err()
    );
}
