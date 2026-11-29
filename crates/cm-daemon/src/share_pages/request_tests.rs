//! Checking what Claude asked of the `cm-pages` tools.

use serde_json::json;

use super::*;

fn now() -> Timestamp {
    "2026-11-20T12:00:00Z".parse().unwrap()
}

#[test]
fn publishing_takes_a_path_or_the_html() {
    let request = publish(
        json!({"title": "  Q4 demo ", "path": "dist/./site/../site"}),
        "/home/me/project",
        now(),
    )
    .unwrap();
    assert_eq!(request.title, "Q4 demo");
    assert_eq!(
        request.content,
        Content::Path("/home/me/project/dist/site".into())
    );
    assert_eq!(request.expires_at, None);
    let inline = publish(json!({"title": "T", "html": "<p>hi</p>"}), "/", now()).unwrap();
    assert_eq!(inline.content, Content::Html("<p>hi</p>".into()));
    let absolute = publish(
        json!({"title": "T", "path": "/tmp/../srv/a.html"}),
        "/x",
        now(),
    );
    assert_eq!(
        absolute.unwrap().content,
        Content::Path("/srv/a.html".into())
    );

    for (arguments, error) in [
        (json!({"title": "T"}), "give either path"),
        (json!({"title": "T", "path": "a", "html": "b"}), "not both"),
        (json!({"title": "T", "path": "~/site"}), "~ is not expanded"),
        (json!({"title": "T", "html": "  "}), "html is empty"),
        (json!({"title": "", "html": "x"}), "title must be"),
        (json!({"title": "a\nb", "html": "x"}), "title must be"),
        (
            json!({"title": "abc\u{202e}gpj", "html": "x"}),
            "title must be",
        ),
        (
            json!({"title": "one\u{2028}two", "html": "x"}),
            "title must be",
        ),
        (
            json!({"title": "x".repeat(121), "html": "x"}),
            "title must be",
        ),
        (
            json!({"title": "T", "html": "x", "public": true}),
            "not valid",
        ),
        (json!({"html": "x"}), "not valid"),
    ] {
        let refused = publish(arguments.clone(), "/home/me", now()).unwrap_err();
        assert!(refused.contains(error), "{arguments}: {refused}");
    }
    let large = "x".repeat(MAX_INLINE_HTML + 1);
    assert!(
        publish(json!({"title": "T", "html": large}), "/", now())
            .unwrap_err()
            .contains("give its path instead")
    );
}

#[test]
fn expiry_comes_in_hours_or_as_a_time() {
    let at = |arguments: Value| publish(arguments, "/", now()).map(|request| request.expires_at);
    assert_eq!(
        at(json!({"title": "T", "html": "x", "expires_in_hours": 24})).unwrap(),
        Some("2026-11-21T12:00:00Z".parse().unwrap())
    );
    assert_eq!(
        at(json!({"title": "T", "html": "x", "expires_in_hours": 0.5})).unwrap(),
        Some("2026-11-20T12:30:00Z".parse().unwrap())
    );
    assert_eq!(
        at(json!({"title": "T", "html": "x", "expires_at": "2026-12-01T18:00:00.250+08:00"}))
            .unwrap(),
        Some("2026-12-01T10:00:00Z".parse().unwrap())
    );
    for (arguments, error) in [
        (json!({"expires_in_hours": 0}), "more than 0"),
        (json!({"expires_in_hours": -3}), "more than 0"),
        (json!({"expires_in_hours": 100_000}), "ten years"),
        (json!({"expires_at": "2026-12-01"}), "with its zone"),
        (
            json!({"expires_at": "2026-11-20T11:00:00Z"}),
            "not in the future",
        ),
        (json!({"expires_at": "2040-01-01T00:00:00Z"}), "ten years"),
        (
            json!({"expires_in_hours": 1, "expires_at": "2026-12-01T00:00:00Z"}),
            "only one",
        ),
    ] {
        let mut arguments = arguments;
        arguments["title"] = json!("T");
        arguments["html"] = json!("x");
        let refused = at(arguments.clone()).unwrap_err();
        assert!(refused.contains(error), "{arguments}: {refused}");
    }
}

#[test]
fn a_page_is_named_by_id_slug_or_link() {
    let id = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    for (given, expected) in [
        (id.to_owned(), PageRef::Id(id.into())),
        (id.to_ascii_uppercase(), PageRef::Id(id.into())),
        ("k3v9q2m7x1ab".into(), PageRef::Slug("k3v9q2m7x1ab".into())),
        (
            "https://cmc.moe/k3v9q2m7x1ab".into(),
            PageRef::Slug("k3v9q2m7x1ab".into()),
        ),
        (
            " https://cmc.moe/k3v9q2m7x1ab/assets/app.js?x=1 ".into(),
            PageRef::Slug("k3v9q2m7x1ab".into()),
        ),
        (
            "http://localhost:58081/k3v9q2m7x1ab#top".into(),
            PageRef::Slug("k3v9q2m7x1ab".into()),
        ),
        (
            "cmc.moe/k3v9q2m7x1ab".into(),
            PageRef::Slug("k3v9q2m7x1ab".into()),
        ),
    ] {
        assert_eq!(target(json!({"page": given})).unwrap(), expected, "{given}");
    }
    for wrong in [
        "",
        "k3v9q2",
        "https://cmc.moe/",
        "https://cmc.moe/../etc",
        "my demo",
    ] {
        assert!(
            target(json!({"page": wrong}))
                .unwrap_err()
                .contains("list_pages shows them"),
            "{wrong}"
        );
    }
}

#[test]
fn an_update_says_what_changes() {
    let update = update(
        json!({"page": "k3v9q2m7x1ab", "never_expires": true}),
        "/",
        now(),
    )
    .unwrap();
    assert_eq!(update.expiry, Some(Expiry::Never));
    assert_eq!(update.content, None);
    let refused = super::update(json!({"page": "k3v9q2m7x1ab"}), "/", now()).unwrap_err();
    assert!(refused.contains("say what to change"), "{refused}");
    let refused = super::update(
        json!({"page": "k3v9q2m7x1ab", "never_expires": true, "expires_in_hours": 2}),
        "/",
        now(),
    )
    .unwrap_err();
    assert!(refused.contains("only one"), "{refused}");
    let content = super::update(
        json!({"page": "k3v9q2m7x1ab", "path": "out/index.html", "title": "New"}),
        "/home/me",
        now(),
    )
    .unwrap();
    assert_eq!(
        content.content,
        Some(Content::Path("/home/me/out/index.html".into()))
    );
    assert_eq!(content.title.as_deref(), Some("New"));
    assert_eq!(
        enable(json!({"page": "k3v9q2m7x1ab", "enabled": false})).unwrap(),
        (PageRef::Slug("k3v9q2m7x1ab".into()), false)
    );
    assert!(enable(json!({"page": "k3v9q2m7x1ab"})).is_err());
    assert!(nothing(Value::Null).is_ok());
    assert!(nothing(json!({})).is_ok());
    assert!(nothing(json!({"all": true})).is_err());
}
