//! The store's client against a store server running on this computer, by hand:
//!
//! ```text
//! CM_TEST_STORE_URL=… CM_TEST_STORE_SERVER_KEYS=… CM_TEST_MAILPIT_URL=… \
//! CM_TEST_STORE_SLUG=… CM_TEST_STORE_PUBLISH=… CM_TEST_STORE_TAMPER=… CM_TEST_STORE_DISABLE=… \
//! cargo test -p cm-daemon --lib app_store::real_tests -- --ignored --nocapture
//! ```
//!
//! It signs up a new member (the code comes from Mailpit), has `CM_TEST_STORE_PUBLISH` publish
//! the plugin `CM_TEST_STORE_SLUG` for them, signed with the development store key (`{email}` is
//! the member's address), and goes through what the app does with the store. Then
//! `CM_TEST_STORE_TAMPER` changes one byte of the zip the server keeps (`{sha256}`; run twice,
//! it puts it back) and `CM_TEST_STORE_DISABLE` has the staff disable the plugin (`{slug}`).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_model::{Language, Preferences, Profile};
use cm_platform::{MemoryStore, Paths, SecretStore};
use cm_proto::{
    AddStoreComment, AuthPurpose, ErrorCode, LikeStoreComment, PluginBlockAction, PluginSupport,
    PreviewPlugin, RegisterAccount, ReportToStore, SendAuthCode, SetStoreRating, StoreCatalogQuery,
    StoreCommentTarget, StoreCommentsQuery, StoreImageQuery, StorePluginQuery, StoreRatingsQuery,
    StoreReportReason, StoreReportTarget, StoreSlug,
};
use tempfile::TempDir;
use tokio::sync::watch;

use super::AppStore;
use crate::auth::{Auth, AuthSetup, Membership, ServerConfig, SigningKeys};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// What Cloudflare's always-passing test site key hands out.
const TURNSTILE: &str = "XXXX.DUMMY.TOKEN.XXXX";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// Runs `CM_TEST_STORE_<name>` with `{key}` replaced by `value`; its output.
#[allow(clippy::disallowed_methods)] // A test running the server's own tools, not the daemon.
fn hook(name: &str, key: &str, value: &str) -> String {
    let command = env(&format!("CM_TEST_STORE_{name}")).replace(&format!("{{{key}}}"), value);
    let output = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(&command)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{name}: {said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    said
}

/// The newest code Mailpit holds for `email`.
async fn code_for(email: &str) -> String {
    let mailpit = env("CM_TEST_MAILPIT_URL");
    let http = reqwest::Client::new();
    let get = |url: url::Url| {
        let http = http.clone();
        async move {
            let bytes = http.get(url).send().await.unwrap().bytes().await.unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        }
    };
    for _ in 0..100 {
        let mut search = url::Url::parse(&format!("{mailpit}/api/v1/search")).unwrap();
        search
            .query_pairs_mut()
            .append_pair("query", &format!("to:\"{email}\""))
            .append_pair("limit", "1");
        if let Some(id) = get(search).await["messages"][0]["ID"].as_str() {
            let message =
                get(url::Url::parse(&format!("{mailpit}/api/v1/message/{id}")).unwrap()).await;
            let text = message["Text"].as_str().unwrap_or_default();
            if let Some(code) = text
                .split(|character: char| !character.is_ascii_digit())
                .find(|run| run.len() == 6)
            {
                return code.to_owned();
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no code arrived for {email}");
}

struct Member {
    auth: Arc<Auth>,
    paths: Paths,
    email: String,
    _preferences: watch::Sender<Preferences>,
}

async fn sign_up(folder: &Path, name: &str) -> Member {
    let paths = Paths::with_root(Profile::Dev, folder.join("data"));
    let keys = SigningKeys::parse(&env("CM_TEST_STORE_SERVER_KEYS")).unwrap();
    let config = ServerConfig::new(&env("CM_TEST_STORE_URL"), keys).unwrap();
    let (preferences, watched) = watch::channel(Preferences::default());
    let auth = Auth::open(
        Membership::Server(config),
        AuthSetup {
            paths: &paths,
            secrets: Arc::new(MemoryStore::new()) as Arc<dyn SecretStore>,
            store: StoreHandle::new(cm_store::Store::open_in_memory().unwrap()),
            events: EventBus::new(),
            preferences: watched,
        },
    )
    .await;
    let email = format!(
        "cm-store-test-{}-{name}@example.com",
        jiff::Timestamp::now().as_second()
    );
    auth.send_code(SendAuthCode {
        email: email.clone(),
        purpose: AuthPurpose::Register,
        turnstile_token: TURNSTILE.into(),
    })
    .await
    .unwrap();
    let code = code_for(&email).await;
    auth.register(RegisterAccount {
        email: email.clone(),
        code,
    })
    .await
    .unwrap();
    assert!(auth.is_signed_in());
    println!("signed up {email}");
    Member {
        auth,
        paths,
        email,
        _preferences: preferences,
    }
}

#[tokio::test]
#[ignore = "needs a store server on this computer"]
async fn the_store_on_a_real_server() {
    let folder = TempDir::new().unwrap();
    let member = sign_up(&folder.path().join("developer"), "developer").await;
    let slug = env("CM_TEST_STORE_SLUG");
    println!("{}", hook("PUBLISH", "email", &member.email).trim());

    let store = AppStore::new(Arc::clone(&member.auth), EventBus::new(), &member.paths);
    assert!(
        store.installable(),
        "a build without a server trusts the development key"
    );
    store.refresh_status().await;
    assert!(store.status().open);

    // The catalog, a search and the plugin's page.
    let catalog = store
        .catalog(StoreCatalogQuery::default(), Language::ZhTw)
        .await
        .unwrap();
    let listed = catalog
        .items
        .iter()
        .find(|item| item.slug == slug)
        .expect("the plugin is listed");
    assert!(catalog.total >= 1);
    assert_eq!(listed.support, PluginSupport::Supported);
    let query = StoreCatalogQuery {
        q: Some(slug.clone()),
        ..StoreCatalogQuery::default()
    };
    let found = store.catalog(query, Language::En).await.unwrap();
    assert!(found.items.iter().any(|item| item.slug == slug));
    let page = store
        .plugin_page(
            StorePluginQuery {
                slug: slug.clone(),
                language: None,
            },
            Language::ZhCn,
        )
        .await
        .unwrap();
    assert_eq!(
        (page.id.as_str(), page.version.as_str()),
        (listed.id.as_str(), listed.version.as_str())
    );
    assert!(page.description.is_some());
    println!(
        "page: {} {} ({:?}), {} screenshots",
        page.name,
        page.version,
        page.language,
        page.screenshots.len()
    );

    // Its icon, from the server and then from this computer.
    let path = page.icon.clone().expect("an icon");
    let icon = store
        .image(StoreImageQuery { path: path.clone() })
        .await
        .unwrap();
    assert!(icon.data_url.starts_with("data:image/png;base64,"));
    assert_eq!(store.image(StoreImageQuery { path }).await.unwrap(), icon);

    // The install panel, from the signed document.
    let preview = store
        .preview(
            PreviewPlugin {
                slug: slug.clone(),
                version: None,
                language: None,
            },
            Language::ZhTw,
        )
        .await
        .unwrap();
    assert_eq!(preview.id, page.id);
    assert_eq!(preview.blocked, None);
    let scopes: Vec<&str> = preview
        .abilities
        .sees
        .iter()
        .chain(&preview.abilities.does)
        .map(|ability| ability.scope.as_str())
        .collect();
    println!("panel: {} may {scopes:?}", preview.name);
    assert!(!scopes.is_empty());

    // The package: downloaded, checked, and checked again later.
    let package = store.package(&slug, None).await.unwrap();
    assert_eq!(package.id(), preview.package);
    let zip = store
        .download(&package, &folder.path().join("packages"), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::metadata(&zip).unwrap().len(),
        package.document.package.size
    );
    assert_eq!(store.verify(&package.envelope).unwrap(), package.document);
    let mut json = URL_SAFE_NO_PAD.decode(&package.envelope.payload).unwrap();
    let at = json
        .windows(slug.len())
        .position(|window| window == slug.as_bytes())
        .unwrap();
    json[at] = json[at].to_ascii_uppercase();
    let mut changed = package.envelope.clone();
    changed.payload = URL_SAFE_NO_PAD.encode(&json);
    let refused = store.verify(&changed).unwrap_err();
    assert_eq!(refused.code, ErrorCode::PluginPackageInvalid);
    assert_eq!(refused.param("reason"), Some("signature"));

    // One byte of the zip changed on the server.
    let sha256 = &package.document.package.sha256;
    hook("TAMPER", "sha256", sha256);
    let tampered = store
        .download(&package, &folder.path().join("tampered"), &|_, _| {})
        .await;
    hook("TAMPER", "sha256", sha256);
    let refused = tampered.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PluginPackageInvalid);
    assert!(
        !folder
            .path()
            .join("tampered")
            .join(format!("{sha256}.zip"))
            .exists()
    );
    println!(
        "a zip with one byte changed: {}",
        refused.param("reason").unwrap_or_default()
    );

    // Installed here; a developer can't rate their own plugin.
    store.report_installed(&slug, &package.document.version);
    assert!(!store.send_reports().await, "the store took the report");
    let own = store
        .set_rating(SetStoreRating {
            slug: slug.clone(),
            stars: 5,
            text: None,
        })
        .await
        .unwrap_err();
    assert_eq!(own.code, ErrorCode::InvalidRequest);
    assert_eq!(own.param("field"), Some("slug"));

    // Another member installs it, rates it and asks; the developer answers.
    let other = sign_up(&folder.path().join("member"), "member").await;
    let theirs = AppStore::new(Arc::clone(&other.auth), EventBus::new(), &other.paths);
    theirs.refresh_status().await;
    let before = theirs
        .rating(StoreSlug { slug: slug.clone() })
        .await
        .unwrap();
    assert!(!before.can_rate, "not installed yet");
    theirs.report_installed(&slug, &package.document.version);
    assert!(!theirs.send_reports().await);
    let rated = theirs
        .set_rating(SetStoreRating {
            slug: slug.clone(),
            stars: 4,
            text: Some("每天早上都用。".into()),
        })
        .await
        .unwrap();
    assert_eq!(rated.mine.as_ref().map(|mine| mine.stars), Some(4));
    assert_eq!((rated.rating.count, rated.rating.stars[3]), (1, 1));
    let reviews = theirs
        .ratings(StoreRatingsQuery {
            slug: slug.clone(),
            cursor: None,
        })
        .await
        .unwrap();
    assert!(
        reviews
            .items
            .iter()
            .any(|review| review.mine && review.stars == 4)
    );
    let question = theirs
        .add_comment(AddStoreComment {
            slug: slug.clone(),
            text: "可以換成攝氏嗎？\u{202e}".into(),
            parent: None,
        })
        .await
        .unwrap();
    assert_eq!(question.text.as_deref(), Some("可以換成攝氏嗎？"));
    let answer = store
        .add_comment(AddStoreComment {
            slug: slug.clone(),
            text: "已經可以了。".into(),
            parent: Some(question.id.clone()),
        })
        .await
        .unwrap();
    assert_eq!(answer.root.as_deref(), Some(question.id.as_str()));
    assert!(
        answer
            .author
            .as_ref()
            .is_some_and(|author| author.is_author)
    );
    let liked = theirs
        .like_comment(LikeStoreComment {
            comment: answer.id.clone(),
            liked: true,
        })
        .await
        .unwrap();
    assert_eq!((liked.likes, liked.liked), (1, true));
    let comments = theirs
        .comments(StoreCommentsQuery {
            slug: slug.clone(),
            sort: None,
            root: None,
            cursor: None,
        })
        .await
        .unwrap();
    let asked = comments
        .items
        .iter()
        .find(|listed| listed.id == question.id)
        .expect("the question is listed");
    assert!(asked.mine && asked.author_replied && asked.replies == 1);
    let replies = theirs
        .comments(StoreCommentsQuery {
            slug: slug.clone(),
            sort: None,
            root: Some(question.id.clone()),
            cursor: None,
        })
        .await
        .unwrap();
    assert!(
        replies
            .items
            .iter()
            .any(|reply| reply.id == answer.id && reply.liked)
    );
    let not_theirs = theirs
        .remove_comment(StoreCommentTarget {
            comment: answer.id.clone(),
        })
        .await
        .unwrap_err();
    println!("removing another's comment: {:?}", not_theirs.code);
    store
        .remove_comment(StoreCommentTarget {
            comment: answer.id.clone(),
        })
        .await
        .unwrap();
    theirs
        .report(ReportToStore {
            target: StoreReportTarget::Plugin { slug: slug.clone() },
            reason: StoreReportReason::Misleading,
            text: Some("說明和實際不同".into()),
        })
        .await
        .unwrap();
    let removed = theirs
        .remove_rating(StoreSlug { slug: slug.clone() })
        .await
        .unwrap();
    assert_eq!(removed.mine, None);
    theirs.report_removed(&slug);
    assert!(!theirs.send_reports().await);

    // The blocklist, fetched signed out as well: the plugin is listed right after the staff
    // disable it.
    store.refresh_blocklist().await;
    let mut changes = store.blocklist_changes();
    let before = *changes.borrow_and_update();
    assert!(before > 0, "a blocklist was adopted");
    assert_eq!(store.blocked(&page.id, &page.version), None);
    member.auth.logout().await.unwrap();
    store.publish_status();
    assert!(!store.status().open);
    println!("{}", hook("DISABLE", "slug", &slug).trim());
    store.refresh_blocklist().await;
    assert!(changes.has_changed().unwrap());
    assert!(*changes.borrow_and_update() > before);
    let blocked = store
        .blocked(&page.id, &page.version)
        .expect("the plugin is blocked");
    assert_eq!(blocked.action, PluginBlockAction::Disable);
    println!("blocked: {}", blocked.reason);

    // Kept for the next start, which checks it again.
    let restarted = AppStore::new(Arc::clone(&member.auth), EventBus::new(), &member.paths);
    assert_eq!(
        restarted
            .blocked(&page.id, &page.version)
            .map(|block| block.action),
        Some(PluginBlockAction::Disable)
    );
}
