use super::public_key::tests::encoded;
use super::*;

fn line(fill: u8) -> String {
    format!("ssh-ed25519 {}", encoded(fill))
}

fn refusal(error: InstanceError) -> LocalSshKeysError {
    match error {
        InstanceError::LocalSshKeys(error) => error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_request_names_each_distinct_key_once_without_its_comment() {
    let keys = [
        format!("{} zoe@laptop", line(1)),
        line(2),
        format!("{} cm-local-access", line(1)),
    ];
    assert_eq!(
        request(&keys).unwrap(),
        format!("{{\"keys\":[\"{}\",\"{}\"]}}\n", encoded(1), encoded(2)).into_bytes()
    );
    assert_eq!(&request(&[]).unwrap()[..], b"{\"keys\":[]}\n");
}

#[test]
fn the_largest_request_fits_the_helpers_header() {
    let keys: Vec<String> = (0u8..)
        .take(MAX_LOCAL_SSH_KEYS)
        .map(|fill| format!("{} {}", line(fill), "c".repeat(400)))
        .collect();
    assert!(SCRIPT.contains("HEADER_LIMIT = 4096\n"));
    assert!(request(&keys).unwrap().len() <= 4096);

    let one_more: Vec<String> = (0u8..).take(MAX_LOCAL_SSH_KEYS + 1).map(line).collect();
    assert!(matches!(
        request(&one_more),
        Err(LocalSshKeysError::TooManyKeys { count }) if count == MAX_LOCAL_SSH_KEYS + 1
    ));
}

#[test]
fn a_bad_key_refuses_the_whole_request_and_is_named() {
    let cases = [
        (format!("no-pty {}", line(2)), PublicKeyProblem::NotEd25519),
        (
            format!("{}\n{}", line(2), line(3)),
            PublicKeyProblem::ControlCharacter,
        ),
        ("ssh-ed25519 AAAA".to_owned(), PublicKeyProblem::Malformed),
    ];
    for (bad, expected) in cases {
        let error = request(&[line(1), bad.clone()]).unwrap_err();
        assert_eq!(error.to_string(), "key 2 is not accepted", "{bad:?}");
        assert!(
            matches!(
                &error,
                LocalSshKeysError::InvalidKey { index: 1, problem } if *problem == expected
            ),
            "{bad:?}: {error:?}"
        );
    }
}

#[test]
fn maps_the_helpers_answers() {
    parse(b"{\"state\":\"saved\"}\n").unwrap();
    assert!(matches!(
        refusal(parse(b"{\"state\":\"reverted\"}\n").unwrap_err()),
        LocalSshKeysError::Reverted
    ));
    for expected in ["folder", "owner", "link", "special", "size"] {
        let answer = format!("{{\"state\":\"refused\",\"reason\":\"{expected}\"}}\n");
        assert!(
            matches!(
                refusal(parse(answer.as_bytes()).unwrap_err()),
                LocalSshKeysError::Unsupported { reason } if reason == expected
            ),
            "{expected}"
        );
    }
}

#[test]
fn rejects_answers_that_are_not_one_known_line() {
    for answer in [
        &b""[..],
        b"\n",
        b"{\"state\":\"saved\"}",
        b"{\"state\":\"saved\"}\n\n",
        b"{\"state\":\"saved\"}\n{\"state\":\"saved\"}\n",
        b"warning\n{\"state\":\"saved\"}\n",
        b"{\"state\":\"missing\"}\n",
        b"{\"state\":\"refused\"}\n",
        b"{\"state\":\"refused\",\"reason\":\"\x1b[31mmood\"}\n",
        b"{}\n",
        b"saved\n",
        b"\xff\xfe\n",
    ] {
        match parse(answer).unwrap_err() {
            InstanceError::GuestCommand { action, detail } => {
                assert_eq!(action, "updating authorized_keys");
                assert!(detail.starts_with("unexpected answer from Linux: "));
                assert!(!detail.chars().any(char::is_control), "{detail:?}");
            }
            other => panic!("{answer:?}: {other:?}"),
        }
    }
}

#[test]
fn the_helper_runs_as_the_user_and_shares_our_limits() {
    assert!(!SCRIPT.contains("sudo"));
    for needed in [
        "O_NOFOLLOW",
        "os.rename(",
        "os.fsync(",
        "fcntl.flock(",
        "MARKER = b\"cm-local-access\"\n",
        &format!("MAX_KEYS = {MAX_LOCAL_SSH_KEYS}\n"),
    ] {
        assert!(SCRIPT.contains(needed), "{needed}");
    }
    assert!(command().starts_with("python3 -I -c '"));
    // One argument for `sh -c`, far below Linux's 128 KiB limit for a single argument.
    assert!(cm_guest::quote(&command()).len() < 64 * 1024);
}
