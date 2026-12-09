//! A private key's lines: its armor, from `-----BEGIN … PRIVATE KEY-----` to `-----END …`, and
//! its base64 body, also where the end of a log cut the armor off.

const KEY_BEGIN: &str = "-----BEGIN ";
const KEY_END: &str = "-----END ";
const PRIVATE_KEY: &str = "PRIVATE KEY";
/// The widths a key's body is written in, a line each: PEM's 64 characters and OpenSSH's 70.
const BODY_WIDTHS: [usize; 2] = [64, 70];

/// How a line stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    Clear,
    /// It looks like a secret by itself: on its own, or as a private key's armor or body.
    Secret,
    /// It is only where a private key's lines are, as before an END whose BEGIN is not there.
    InKey,
}

/// Where a private key's `-----BEGIN` line begins its armor.
pub(super) fn key_begins(line: &str) -> Option<usize> {
    line.find(KEY_BEGIN).filter(|_| line.contains(PRIVATE_KEY))
}

fn is_key_end(line: &str) -> bool {
    line.contains(KEY_END) && line.contains(PRIVATE_KEY)
}

/// Each of `lines` with how it stands (`super::marked`).
pub(super) fn seen<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<(&'a str, Seen)> {
    let mut seen: Vec<(&str, Seen)> = Vec::new();
    let mut is_in_key = false;
    let mut since = 0;
    for line in lines {
        let (how, ends_key) = if is_in_key {
            is_in_key = !line.contains(KEY_END);
            (Seen::Secret, !is_in_key)
        } else if let Some(at) = key_begins(line) {
            is_in_key = !line[at..].contains(KEY_END);
            (Seen::Secret, !is_in_key)
        } else if is_key_end(line) {
            for (_, earlier) in &mut seen[since..] {
                if *earlier == Seen::Clear {
                    *earlier = Seen::InKey;
                }
            }
            (Seen::Secret, true)
        } else if super::is_secret_line(line) {
            (Seen::Secret, false)
        } else {
            (Seen::Clear, false)
        };
        seen.push((line, how));
        if ends_key {
            since = seen.len();
        }
    }
    mark_bodies(&mut seen);
    seen
}

/// Marks what reads as a key's body wherever it is, as the end of a log may begin and end inside
/// a key: two lines or more of base64 at a key's width, the last one maybe shorter, and the
/// first one too when the text begins with it. One line alone is not, nor a long token, an
/// encoded picture or a digest: only a key's armor around it says so. Not in the armor of what
/// is no secret, a certificate or a public key.
fn mark_bodies(seen: &mut [(&str, Seen)]) {
    let lines: Vec<Option<&str>> = in_the_open(seen);
    let mut index = 0;
    while index < lines.len() {
        let Some(width) = lines[index].and_then(body_width) else {
            index += 1;
            continue;
        };
        let mut end = index;
        while lines
            .get(end)
            .copied()
            .flatten()
            .is_some_and(|line| is_full(line, width))
        {
            end += 1;
        }
        let begins = if index == 1 && lines[0].is_some_and(|line| is_cut_off(line, width)) {
            0
        } else {
            index
        };
        if lines
            .get(end)
            .copied()
            .flatten()
            .is_some_and(|line| is_last(line, width))
        {
            end += 1;
        }
        if end - begins >= 2 {
            for (_, how) in &mut seen[begins..end] {
                *how = Seen::Secret;
            }
        }
        index = end;
    }
}

/// Each line, trimmed, unless it is inside the armor of what is no secret.
fn in_the_open<'a>(seen: &[(&'a str, Seen)]) -> Vec<Option<&'a str>> {
    let mut is_public = false;
    seen.iter()
        .map(|(line, _)| {
            if line.contains(KEY_BEGIN) {
                is_public = !line.contains(PRIVATE_KEY);
            } else if line.contains(KEY_END) {
                is_public = false;
                return None;
            }
            (!is_public).then(|| line.trim())
        })
        .collect()
}

/// Base64 alone on its line, `=` only at its end.
fn is_base64(line: &str) -> bool {
    let body = line.trim_end_matches('=');
    !body.is_empty()
        && line.len() - body.len() <= 2
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

/// The width of a key's body this line is a whole line of.
fn body_width(line: &str) -> Option<usize> {
    BODY_WIDTHS.into_iter().find(|width| is_full(line, *width))
}

/// A whole line of a key's body `width` wide: base64 with capitals, small letters and digits,
/// as a hex digest is not.
fn is_full(line: &str, width: usize) -> bool {
    line.len() == width
        && is_base64(line)
        && line.bytes().any(|byte| byte.is_ascii_uppercase())
        && line.bytes().any(|byte| byte.is_ascii_lowercase())
        && line.bytes().any(|byte| byte.is_ascii_digit())
}

/// The shorter last line of a body: base64 with more than letters in it, as `hZ3Q==`, which a
/// word such as `Done` is not.
fn is_last(line: &str, width: usize) -> bool {
    line.len() < width && is_base64(line) && line.bytes().any(|byte| !byte.is_ascii_alphabetic())
}

/// What is left of a body's line the text was cut in: shorter, and no whole line of a key.
fn is_cut_off(line: &str, width: usize) -> bool {
    line.len() < width && is_base64(line) && body_width(line).is_none()
}

#[cfg(test)]
mod tests {
    use super::super::{marked, secret_line};
    use super::{Seen, mark_bodies};

    const BODY: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";

    fn kept(text: &str) -> Vec<&str> {
        marked(text.lines())
            .into_iter()
            .filter(|(_, is_secret)| !is_secret)
            .map(|(line, _)| line)
            .collect()
    }

    #[test]
    fn leaves_out_a_private_key_from_its_begin_to_its_end() {
        let text = format!(
            "deploying\n-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\n{BODY}\n\
             hZ3Q==\n-----END RSA PRIVATE KEY-----\ndone"
        );
        assert_eq!(kept(&text), ["deploying", "done"]);
        let indented = format!(
            "  -----BEGIN OPENSSH PRIVATE KEY-----\n  {BODY}\n  \
             -----END OPENSSH PRIVATE KEY-----\nok"
        );
        assert_eq!(kept(&indented), ["ok"]);
    }

    #[test]
    fn a_key_without_its_end_is_left_out_to_the_last_line() {
        let text = format!("cat id_ed25519\n-----BEGIN PRIVATE KEY-----\n{BODY}\n{BODY}");
        assert_eq!(kept(&text), ["cat id_ed25519"]);
    }

    #[test]
    fn a_key_whose_begin_was_cut_off_is_left_out_from_the_first_line() {
        // The last lines of a log that began inside a key.
        let tail = format!("{PEM}\nhZ3Q==\n-----END EC PRIVATE KEY-----\nbuilt");
        assert_eq!(kept(&tail), ["built"]);
        assert_eq!(secret_line(&tail), Some(1));
        // Or after a whole one: from right after it.
        let two = format!(
            "-----BEGIN PRIVATE KEY-----\n{BODY}\n-----END PRIVATE KEY-----\nnext\n{BODY}\n\
             -----END PRIVATE KEY-----\nlast"
        );
        assert_eq!(kept(&two), ["last"]);
    }

    #[test]
    fn a_key_on_one_line_leaves_the_lines_after_it() {
        let text = format!(
            "\"private_key\": \"-----BEGIN PRIVATE KEY-----\\n{BODY}\\n-----END PRIVATE KEY-----\\n\",\n\
             \"project_id\": \"app\""
        );
        assert_eq!(kept(&text), ["\"project_id\": \"app\""]);
    }

    #[test]
    fn keeps_certificates_and_public_keys() {
        let text = format!(
            "-----BEGIN CERTIFICATE-----\n{BODY}\n-----END CERTIFICATE-----\n\
             -----BEGIN PUBLIC KEY-----\n{BODY}\n-----END PUBLIC KEY-----"
        );
        assert_eq!(kept(&text).len(), 6);
    }

    #[test]
    fn names_the_end_of_a_key_whose_begin_is_not_there_not_the_first_line() {
        let text = "Notes on the deploy\n-----END PRIVATE KEY-----\nok";
        assert_eq!(secret_line(text), Some(2));
        assert_eq!(kept(text), ["ok"]);
    }

    /// Fake lines of a key's body: PEM's width and OpenSSH's.
    const PEM: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7aB3dE5fG7hJ9";
    const OPENSSH: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW";

    #[test]
    fn leaves_out_a_keys_body_cut_off_at_both_ends() {
        // The end of a log that begins inside a key and was cut before its end.
        let tail = format!("{PEM}\n{PEM}\n{PEM}");
        assert!(kept(&tail).is_empty(), "{tail}");
        let printed = format!("make: printing the key\n  {PEM}\n  {PEM}\n  hZ3Q==\nmake: done");
        assert_eq!(kept(&printed), ["make: printing the key", "make: done"]);
        assert_eq!(secret_line(&printed), Some(2));
        let openssh = format!("{OPENSSH}\n{OPENSSH}\nAAAAC3NzaC1lZDI1NTE5==");
        assert!(kept(&openssh).is_empty(), "{openssh}");
        // Cut inside a line, too.
        let cut = format!("dE5fG7hJ9\n{PEM}\n{PEM}");
        assert!(kept(&cut).is_empty(), "{cut}");
        // Two lines are enough: a whole one and the last.
        assert!(kept(&format!("{PEM}\nhZ3Q==")).is_empty());
    }

    #[test]
    fn keeps_one_line_alone_and_what_is_no_keys_body() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let long = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        let hash = "3fdebcf73a6e1c2b9d4f5a6b7c8d9e0f1a2b3c4d";
        let digest = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let url = "https://example.com/MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";
        // Only a key's armor makes one line alone part of a key.
        for line in [PEM, OPENSSH, long, hash, url, "Building", "dXNlcjpwYXNz"] {
            assert_eq!(kept(line), [line], "{line}");
            assert_eq!(secret_line(line), None, "{line}");
        }
        for text in [
            format!("{long}\n{long}"),
            format!("{digest}\n{digest}\n{digest}"),
            format!("{hash}\n{hash}"),
            format!("{PEM}\nDone"),
            format!("{PEM}\n\n{PEM}"),
            format!("{PEM}\n{OPENSSH}"),
        ] {
            assert_eq!(kept(&text).len(), text.lines().count(), "{text}");
        }
        // A token is its own rule's: the body's never takes a JWT for a key.
        let mut seen = vec![(jwt, Seen::Clear), (jwt, Seen::Clear)];
        mark_bodies(&mut seen);
        assert!(seen.iter().all(|(_, how)| *how == Seen::Clear));
    }
}
