use super::*;

const ORIGINAL: &str = "11111111-2222-4333-8444-555555555555";
const COPY: &str = "22222222-2222-4333-8444-555555555555";

#[test]
fn linux_is_asked_about_a_session_or_about_a_launch() {
    let asked = |candidate| argv(ORIGINAL, &candidate)[4..].to_vec();
    assert_eq!(asked(Candidate::Session(COPY.into())), [ORIGINAL, COPY, ""]);
    let rendezvous = "/tmp/cm-1/s-1.json";
    assert_eq!(
        asked(Candidate::OfLaunch(rendezvous.into())),
        [ORIGINAL, "", rendezvous]
    );
}

#[test]
fn only_a_session_of_its_own_is_taken_for_the_copy() {
    let found = |answer: &str| parse(ORIGINAL, answer.as_bytes());
    let copy = |made_title: Option<&str>| {
        Some(AccountCopy {
            from: ORIGINAL.into(),
            session: COPY.into(),
            made_title: made_title.map(str::to_owned),
        })
    };
    let said = format!(r#"{{"session": "{COPY}", "title": "Hello  there\n (Branch)"}}"#);
    assert_eq!(found(&said), copy(Some("Hello there (Branch)")));
    for untitled in ["null", r#"" ""#] {
        let said = format!(r#"{{"session": "{COPY}", "title": {untitled}}}"#);
        assert_eq!(found(&said), copy(None), "{untitled}");
    }
    let itself = format!(r#"{{"session": "{ORIGINAL}", "title": null}}"#);
    for said in [
        "{}",
        "",
        "Traceback (most recent call last):",
        r#"{"session": "../../notes", "title": null}"#,
        &itself,
    ] {
        assert_eq!(found(said), None, "{said}");
    }
}
