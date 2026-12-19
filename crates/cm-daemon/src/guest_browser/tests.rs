use super::*;

#[test]
fn only_web_pages_and_claudes_links_are_taken_from_linux() {
    assert!(matches!(
        Asked::read("https://example.com/a?b=c"),
        Some(Asked::Page(_))
    ));
    assert!(matches!(
        Asked::read("http://localhost:5173/"),
        Some(Asked::Page(_))
    ));
    assert!(matches!(
        Asked::read("claude://login/callback?code=x"),
        Some(Asked::Claude(_))
    ));
    for link in [
        "",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "mailto:someone@example.com",
        "https://user:secret@example.com/",
        "https://example.com/ a",
    ] {
        assert!(Asked::read(link).is_none(), "{link}");
    }
}
