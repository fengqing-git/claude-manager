use super::*;

fn scrubber() -> Scrubber {
    Scrubber::new(
        &Known {
            own_email: Some("Zoe@Example.com".into()),
            homes: vec!["/Users/me".into(), r"C:\Users\me".into()],
            hidden: vec![
                "hidden-proxy.corp.test".into(),
                "corp-user".into(),
                "corp-pass-9f2".into(),
                "ab".into(),
            ],
        },
        LOG_LINE_CHARS,
    )
}

fn clean(input: &str) -> (String, Counts) {
    let mut counts = Counts::default();
    let output = text(&scrubber(), input, &mut counts);
    (output, counts)
}

#[test]
fn hidden_proxy_settings_never_survive() {
    let (output, counts) =
        clean("connect to HIDDEN-PROXY.corp.test:1080 as corp-user with corp-pass-9f2 failed\n");
    assert_eq!(
        output,
        "connect to <hidden-proxy>:1080 as <hidden-proxy> with <hidden-proxy> failed\n"
    );
    assert_eq!(counts.0[&Mask::HiddenProxy], 3);
    // Two-letter values would mask ordinary words, so they are not literals.
    assert!(clean("ab cd\n").0.contains("ab cd"));
}

#[test]
fn share_links_and_url_credentials_and_queries_go() {
    let (output, _) = clean(concat!(
        "link vless://5f8c2a@node.example.net:443?security=reality&pbk=Zx#Work\n",
        "got https://alice:s3cret@api.example.com/v1/items?token=abc&x=1#frag\n",
        "share https://claude.ai/share/Ab3dEf5gH7iJ9kL1mN3pQ5rS7tU9 opened\n",
        "keep https://claude.hyo.moe/v1/deliveries/7c9e6679-7425-40de-944b-e07fc1f90ae7/file\n",
    ));
    assert!(output.contains("link <proxy-link>\n"), "{output}");
    assert!(
        output.contains("got https://<redacted>@api.example.com/v1/items?<redacted>#<redacted>\n"),
        "{output}"
    );
    assert!(
        output.contains("share https://claude.ai/share/<redacted> opened"),
        "{output}"
    );
    assert!(
        output.contains("/v1/deliveries/7c9e6679-7425-40de-944b-e07fc1f90ae7/file"),
        "{output}"
    );
    for secret in [
        "5f8c2a",
        "s3cret",
        "alice",
        "token=abc",
        "Ab3dEf5gH7iJ9kL1mN3pQ5rS7tU9",
    ] {
        assert!(!output.contains(secret), "{secret} survived: {output}");
    }
}

#[test]
fn tokens_and_secret_fields_are_masked() {
    let input = concat!(
        "Authorization: Bearer abcDEF123456.ghiJKL789\n",
        "key sk-ant-api03-AbCdEfGhIjKlMnOp and ghp_abcdefghijklmnopqrstuvwxyz0123\n",
        "jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.SflKxwRJSMeKKF2QT4fwpM\n",
        "{\"refreshToken\": \"rt-very-secret\", \"password\":\"p@ss w0rd\", \"name\": \"Work\"}\n",
        "proxy password=hunter2 user=bob api_key: k-123\n",
        "code=auth_required status=failed\n",
    );
    let (output, counts) = clean(input);
    for secret in [
        "abcDEF123456",
        "sk-ant-api03",
        "ghp_abcdef",
        "eyJhbGci",
        "rt-very-secret",
        "p@ss w0rd",
        "hunter2",
        "k-123",
    ] {
        assert!(!output.contains(secret), "{secret} survived: {output}");
    }
    // Error codes are what support reads first; they are not secrets.
    assert!(
        output.contains("code=auth_required status=failed"),
        "{output}"
    );
    assert!(output.contains("\"name\": \"Work\""), "{output}");
    assert!(counts.total() >= 7);
}

#[test]
fn only_the_signed_in_email_stays() {
    let (output, counts) = clean("seat zoe@example.com and other.person+x@corp.co.uk\n");
    assert_eq!(output, "seat zoe@example.com and <email>\n");
    assert_eq!(counts.0[&Mask::Email], 1);
}

#[test]
fn public_addresses_go_and_local_ones_stay() {
    let (output, _) = clean(concat!(
        "exit 203.0.113.9 via 8.8.4.4 and 2606:4700:4700::1111\n",
        "vm 10.0.2.15 gw 192.168.64.1 lo 127.0.0.1 ula fd00::1 v1.2.3.4 build 10.0.26100.4349\n",
        "at 08:00:00.123 ok\n",
    ));
    let lines: Vec<&str> = output.lines().collect();
    // 203.0.113.0/24 is a documentation range and stays; real public ones do not.
    assert_eq!(lines[0], "exit 203.0.113.9 via <ip> and <ip>");
    assert_eq!(
        lines[1],
        "vm 10.0.2.15 gw 192.168.64.1 lo 127.0.0.1 ula fd00::1 v1.2.3.4 build 10.0.26100.4349"
    );
    assert_eq!(lines[2], "at 08:00:00.123 ok");
}

#[test]
fn home_folders_and_other_users_are_hidden() {
    let (output, _) = clean(concat!(
        "open /Users/me/Library/Logs/x.log\n",
        "open C:\\Users\\me\\AppData\\Local\\x\n",
        "crash in /Users/someone/Applications/Thing.app\n",
    ));
    assert_eq!(
        output,
        concat!(
            "open ~/Library/Logs/x.log\n",
            "open ~\\AppData\\Local\\x\n",
            "crash in /Users/<user>/Applications/Thing.app\n",
        )
    );
}

#[test]
fn gift_card_keys_and_private_keys_go() {
    let (output, counts) = clean(concat!(
        "redeem 7K2M9-QXD4P-RT8VW-ZB3NE done\n",
        "-----BEGIN OPENSSH PRIVATE KEY-----\n",
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQ\n",
        "-----END OPENSSH PRIVATE KEY-----\n",
        "after\n",
    ));
    assert_eq!(output, "redeem <card-key> done\n<private-key>\nafter\n");
    assert_eq!(counts.0[&Mask::PrivateKey], 1);
}

#[test]
fn long_lines_keep_their_start_and_line_endings_stay() {
    let long = "x".repeat(LOG_LINE_CHARS + 10);
    let (output, _) = clean(&format!("{long}\r\nend"));
    assert!(output.ends_with(" … [10 more characters]\r\nend"));
    let (output, _) = clean("nul\0byte\n");
    assert_eq!(output, "nulbyte\n");
}

#[test]
fn clean_text_is_left_as_it_was() {
    let line = "2026-11-16T08:00:00.123456Z  INFO cm_daemon::instance: account started account=7c9e6679-7425-40de-944b-e07fc1f90ae7 slot=2 phase=ready\n";
    let (output, counts) = clean(line);
    assert_eq!(output, line);
    assert_eq!(counts.total(), 0);
}
