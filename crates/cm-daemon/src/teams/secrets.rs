//! The one check that keeps secrets out of what the crew keeps and passes on (the handbook,
//! cards' notes, specs, what is committed): a private key, every line of it from `-----BEGIN` to
//! `-----END` and lines of what looks like its base64 body anywhere, a well-known token (a JWT
//! too), a password written down (`password=`, `clientSecret:`, `DB_PASS=`, `--password …`,
//! `curl -u user:…`), an `Authorization` header with its value, or a URL with a password in it.
//! It errs on the side of refusing; a refused line can always be written without its value.
//! Every check reads the line once, without regular expressions.

#[path = "secrets/keys.rs"]
mod keys;

use self::keys::{Seen, key_begins};

/// Tokens that start with one of these and go on long enough are someone's credential.
const TOKEN_PREFIXES: &[(&str, usize)] = &[
    ("sk-", 20),
    ("sk_live_", 16),
    ("sk_test_", 16),
    ("rk_live_", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 20),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("xoxa-", 10),
    ("xoxr-", 10),
    ("xapp-", 10),
    ("npm_", 30),
    ("pypi-", 30),
    ("hf_", 30),
    ("AIza", 30),
];

/// Names a value is kept under when it is a secret.
const SECRET_NAMES: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "secret",
    "client_secret",
    "secret_key",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "access_token",
    "auth_token",
    "token",
    "private_key",
];

/// The shortest value after `password=` and the like that counts as one.
const MIN_VALUE_CHARS: usize = 2;
/// The shortest value after a secret's name in a sentence (`log in with password: …`) that
/// counts as one, when it also has a digit or a symbol in it.
const MIN_PROSE_VALUE_CHARS: usize = 6;
/// Words that say how a secret stands rather than what it is (`Status of the token:
/// unchanged`, `password: required`).
const STATE_WORDS: &[&str] = &[
    "unchanged",
    "changed",
    "none",
    "null",
    "nil",
    "n/a",
    "na",
    "unknown",
    "empty",
    "same",
    "ok",
    "okay",
    "yes",
    "no",
    "true",
    "false",
    "set",
    "unset",
    "missing",
    "required",
    "optional",
    "rotated",
    "revoked",
    "valid",
    "invalid",
    "expired",
    "redacted",
    "hidden",
    "removed",
    "pending",
    "needed",
    "provided",
    "given",
    "enabled",
    "disabled",
    "on",
    "off",
];
/// Words that may come before a key on its line: `export KEY=…`, `set KEY=…`, `ENV KEY …`.
const KEY_LEADERS: &[&str] = &["export", "set", "env", "setenv", "declare", "readonly"];

/// The first line (1-based) of `text` that looks like a secret by itself: one that only falls
/// within a private key's lines is not named, its armor or body is.
pub(crate) fn secret_line(text: &str) -> Option<usize> {
    keys::seen(text.lines())
        .iter()
        .position(|(_, seen)| *seen == Seen::Secret)
        .map(|index| index + 1)
}

/// Each of `lines` with whether it holds a secret: one that looks like a secret on its own, and
/// every line of a private key, from its `-----BEGIN` line to its `-----END` line (to the last
/// line when it has none). A key that ends without having begun among `lines`, as in the end of
/// a log, is taken to begin right after the last key before it, or with the first line. Two
/// lines or more of what reads as a key's base64 body, at PEM's or OpenSSH's width, are left out
/// wherever they are, as in a tail that both begins and ends inside a key; not one line alone,
/// nor in a certificate's or public key's armor.
pub(crate) fn marked<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<(&'a str, bool)> {
    keys::seen(lines)
        .into_iter()
        .map(|(line, seen)| (line, seen != Seen::Clear))
        .collect()
}

pub(super) fn is_secret_line(line: &str) -> bool {
    key_begins(line).is_some()
        || words(line).any(is_token)
        || dotted_words(line).any(is_dotted_token)
        || has_named_secret(line)
        || has_compound_secret(line)
        || has_flag_secret(line)
        || has_user_password(line)
        || has_url_password(line)
        || has_bearer_token(line)
        || has_authorization(line)
}

/// Runs of characters a token is made of.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|character: char| {
        !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    })
    .filter(|word| !word.is_empty())
}

fn is_token(word: &str) -> bool {
    if is_aws_key(word) {
        return true;
    }
    TOKEN_PREFIXES.iter().any(|(prefix, rest)| {
        word.strip_prefix(prefix)
            .is_some_and(|tail| tail.len() >= *rest && tail.chars().any(|c| c.is_ascii_digit()))
    })
}

/// Runs of the characters a dotted token is made of: a JWT, `ya29.…`, `AQ.…`, `SG.….…`.
fn dotted_words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|character: char| {
        !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
    })
    .filter(|word| word.len() >= 20)
}

/// Base64url, as JWTs and these tokens are written.
fn is_base64url(part: &str) -> bool {
    part.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn is_dotted_token(word: &str) -> bool {
    let word = word.trim_end_matches('.');
    if let Some(rest) = word.strip_prefix("ya29.") {
        return rest.len() >= 20
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
    }
    let parts: Vec<&str> = word.split('.').collect();
    match parts.as_slice() {
        // Google's newer API keys.
        ["AQ", key] => key.len() >= 30 && is_base64url(key),
        // SendGrid: `SG.` and two parts.
        ["SG", id, key] => {
            id.len() >= 16 && key.len() >= 16 && is_base64url(id) && is_base64url(key)
        }
        // A JWT: a JSON header (`{"` is `eyJ`), its claims and a signature.
        [header, claims, signature] => {
            header.starts_with("eyJ")
                && header.len() >= 10
                && claims.len() >= 10
                && signature.len() >= 10
                && parts.iter().all(|part| is_base64url(part))
        }
        _ => false,
    }
}

/// `AKIA` or `ASIA` and sixteen capital letters or digits.
fn is_aws_key(word: &str) -> bool {
    word.len() == 20
        && (word.starts_with("AKIA") || word.starts_with("ASIA"))
        && word[4..]
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

/// `password = hunter22`, `secret=x7`, `"api_key": "…"`, `TOKEN: …` with a real value (not
/// `$VAR`, `<placeholder>`, `{{ template }}`, `****` or a word for how it stands). In a sentence
/// (`Status of the token: unchanged`) the value must look like a secret: long enough, with a
/// digit or a symbol in it.
fn has_named_secret(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    SECRET_NAMES.iter().any(|name| {
        lower.match_indices(name).any(|(at, _)| {
            let before = lower[..at].chars().next_back();
            if before.is_some_and(|c| c.is_ascii_alphanumeric()) {
                return false;
            }
            names_value(&lower[..at], &lower[at + name.len()..], true)
        })
    })
}

/// What follows a secret's name on its line, when it gives it a value: `= value`, `: value`.
/// `before` is the line before the name, `rest` the line after it, `may_colon` whether `:`
/// gives a value too.
fn names_value(before: &str, rest: &str, may_colon: bool) -> bool {
    let rest = rest.trim_start_matches(['"', '\'', ' ', '\t']);
    let (is_assignment, value) = match rest.strip_prefix('=') {
        Some(value) => (true, value),
        None => match rest.strip_prefix(':').filter(|_| may_colon) {
            Some(value) => (false, value),
            None => return false,
        },
    };
    let value = value
        .trim_start_matches([' ', '\t', '"', '\''])
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
        .next()
        .unwrap_or("");
    if !is_real_value(&value.to_ascii_lowercase()) {
        return false;
    }
    is_assignment || is_key_position(before) || looks_secret(value)
}

/// Identifiers (`clientSecret`, `DB_PASS`, `signing-key`) and where each starts.
fn identifiers(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = None;
    line.char_indices()
        .chain(std::iter::once((line.len(), ' ')))
        .filter_map(move |(at, character)| {
            let is_part = character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.');
            match (is_part, start) {
                (true, None) => {
                    start = Some(at);
                    None
                }
                (false, Some(from)) => {
                    start = None;
                    Some((from, &line[from..at]))
                }
                _ => None,
            }
        })
}

/// An identifier's words, lowercased: split at `_`, `-`, `.` and where a capital follows a
/// small letter or a digit (`clientSecret` is `client`, `secret`).
fn parts_of(identifier: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut previous: Option<char> = None;
    for character in identifier.chars() {
        if matches!(character, '_' | '-' | '.') {
            previous = None;
            continue;
        }
        let is_boundary = previous.is_none()
            || (character.is_ascii_uppercase()
                && previous
                    .is_some_and(|before| before.is_ascii_lowercase() || before.is_ascii_digit()));
        if is_boundary {
            parts.push(String::new());
        }
        if let Some(part) = parts.last_mut() {
            part.push(character.to_ascii_lowercase());
        }
        previous = Some(character);
    }
    parts
}

/// Words an identifier ends with when it names a secret.
const SECRET_ENDINGS: &[&str] = &["password", "passwd", "pwd", "passphrase", "secret", "token"];
/// The word before `key` when the two name a secret (`apiKey`, `signing_key`).
const SECRET_KEYS: &[&str] = &[
    "api",
    "secret",
    "private",
    "access",
    "signing",
    "encryption",
    "master",
    "client",
];

/// How an identifier names a secret: not at all, plainly, or as `pass`, which also ends words
/// that are not secrets (`first_pass`) and so counts only in `KEY_PASS: …` or with `=`.
#[derive(PartialEq, Eq)]
enum Naming {
    No,
    Secret,
    Pass,
}

fn naming(identifier: &str) -> Naming {
    let parts = parts_of(identifier);
    // `--no-password`: a switch that turns one off.
    if parts.first().is_some_and(|first| first == "no") {
        return Naming::No;
    }
    let (last, before) = match parts.as_slice() {
        [.., before, last] => (last.as_str(), Some(before.as_str())),
        [last] => (last.as_str(), None),
        [] => return Naming::No,
    };
    if SECRET_ENDINGS.contains(&last)
        || (last == "key" && before.is_some_and(|before| SECRET_KEYS.contains(&before)))
        || (last == "apikey")
    {
        return Naming::Secret;
    }
    if last == "pass" && before.is_some() {
        return Naming::Pass;
    }
    Naming::No
}

/// `clientSecret: …`, `accessToken=…`, `signing_key: …`, `DB_PASS=…`: a compound or camelCase
/// name of a secret given a value, which [`has_named_secret`] does not split.
fn has_compound_secret(line: &str) -> bool {
    identifiers(line).any(|(at, identifier)| {
        let may_colon = match naming(identifier) {
            Naming::No => return false,
            Naming::Secret => true,
            // An environment variable's name: `SMTP_PASS: …` in a compose file.
            Naming::Pass => identifier
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_'),
        };
        let lower = line.to_ascii_lowercase();
        names_value(&lower[..at], &line[at + identifier.len()..], may_colon)
    })
}

/// `--password hunter2`, `--api-token 'x7…'`: a command's option for a secret and the value
/// after it. A plain small word after it (`--password to prompt`) is a sentence, not a value.
fn has_flag_secret(line: &str) -> bool {
    line.match_indices("--").any(|(at, _)| {
        let rest = &line[at + 2..];
        let name_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if name.is_empty() || naming(name) == Naming::No {
            return false;
        }
        let after = &rest[name_end..];
        let Some(spaced) = after.strip_prefix([' ', '\t']) else {
            return false;
        };
        let word = spaced.split_whitespace().next().unwrap_or("");
        let is_quoted = word.starts_with(['"', '\'']);
        let value = word.trim_matches(['"', '\'']);
        !value.starts_with('-')
            && is_real_value(&value.to_ascii_lowercase())
            && (is_quoted || !value.chars().all(|c| c.is_ascii_lowercase()))
    })
}

/// `curl -u user:password`, `--user user:password`: credentials given to a command.
fn has_user_password(line: &str) -> bool {
    let mut words = line.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let given = match word {
            "-u" | "--user" => words.peek().copied(),
            _ => word.strip_prefix("--user="),
        };
        let password = given
            .map(|given| given.trim_matches(['"', '\'']))
            .and_then(|given| given.split_once(':'))
            .map(|(_, password)| password);
        // `docker run -u 1000:1000` gives a user and a group, not a password.
        if password.is_some_and(|password| {
            password.len() >= 2
                && !password.starts_with(['$', '<', '{', '%'])
                && !password.bytes().all(|byte| byte.is_ascii_digit())
        }) {
            return true;
        }
    }
    false
}

/// Ways an `Authorization` header names its scheme before the credentials.
const AUTH_SCHEMES: &[&str] = &["basic", "bearer", "token", "digest", "apikey", "key"];

/// `Authorization: Basic dXNlcjpwYXNz`, `authorization=Token abc…`, or a header given its value
/// bare.
fn has_authorization(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.match_indices("authorization").any(|(at, name)| {
        let rest = lower[at + name.len()..].trim_start_matches(['"', '\'', ' ', '\t']);
        let Some(given) = rest.strip_prefix([':', '=']) else {
            return false;
        };
        let offset = line.len() - given.len();
        let mut words = line[offset..]
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ','))
            .filter(|word| !word.is_empty());
        let Some(first) = words.next() else {
            return false;
        };
        let has_scheme = AUTH_SCHEMES.contains(&first.to_ascii_lowercase().as_str());
        let credentials = if has_scheme {
            words.next().unwrap_or("")
        } else {
            first
        };
        // Base64 after a scheme may be letters only, but not one plain word.
        let is_mixed = credentials.chars().any(|c| c.is_ascii_uppercase())
            && credentials.chars().any(|c| c.is_ascii_lowercase());
        credentials.len() >= 8
            && !credentials.starts_with(['$', '<', '{', '%'])
            && (credentials.chars().any(|c| !c.is_ascii_alphabetic()) || (has_scheme && is_mixed))
    })
}

/// Whether a name that `before` comes before on its line is a key, not a word of a sentence:
/// nothing but quotes, list marks, braces or `export` before its own identifier.
fn is_key_position(before: &str) -> bool {
    let start = before
        .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .trim_end_matches(['"', '\'', ' ', '\t', '-', '*', '{', ',', '[']);
    let start = start.trim();
    start.is_empty() || KEY_LEADERS.contains(&start)
}

/// A value with a digit or a symbol in it, long enough to be someone's password or key.
fn looks_secret(value: &str) -> bool {
    value.chars().count() >= MIN_PROSE_VALUE_CHARS
        && value.chars().any(|c| !c.is_ascii_alphabetic())
}

fn is_real_value(value: &str) -> bool {
    let bare = value.trim_end_matches(['.', '!', ')']);
    bare.chars().count() >= MIN_VALUE_CHARS
        && !bare.starts_with(['$', '<', '{', '%', '('])
        && !bare
            .chars()
            .all(|c| matches!(c, '*' | 'x' | 'X' | '.' | '•'))
        && !STATE_WORDS.contains(&bare)
}

/// `scheme://user:password@host`.
fn has_url_password(line: &str) -> bool {
    line.match_indices("://").any(|(at, _)| {
        let rest = &line[at + 3..];
        let authority = rest
            .split(|c: char| c == '/' || c.is_whitespace())
            .next()
            .unwrap_or("");
        authority.rsplit_once('@').is_some_and(|(credentials, _)| {
            credentials.split_once(':').is_some_and(|(_, password)| {
                password.len() >= 3 && !password.starts_with(['$', '<', '{', '%'])
            })
        })
    })
}

/// `Authorization: Bearer <a long token>`.
fn has_bearer_token(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.match_indices("bearer ").any(|(at, _)| {
        line[at + "bearer ".len()..]
            .split_whitespace()
            .next()
            .is_some_and(|token| token.len() >= 20 && !token.starts_with(['$', '<', '{']))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_keys_tokens_and_passwords() {
        for line in [
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "-----BEGIN RSA PRIVATE KEY-----",
            "export ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnopqrstu1234",
            "token ghp_0123456789abcdefghijABCDEFGHIJ",
            "github_pat_11ABCDEFG0123456789_abcdefghijklmnop",
            "aws: AKIAIOSFODNN7EXAMPLE",
            "slack xoxb-1234567890-abcdefghij",
            "password=hunter22",
            "DB_PASSWORD: correct-horse-battery",
            "\"api_key\": \"0123456789abcdef\"",
            "psql postgres://admin:s3cretpw@db.internal:5432/app",
            "curl -H 'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig'",
            "npm_abcdefghijklmnopqrstuvwxyz0123456789",
            "secret=x7",
            "password: hunter2",
            "export DB_PASSWORD=pw",
            "- token: x7",
            "{\"secret\": \"x7\"}",
            "Log in with password: hunter2 after the reset.",
            "https://api.example.com/v1?access_token=abc123",
        ] {
            assert!(is_secret_line(line), "{line}");
        }
    }

    #[test]
    fn refuses_camel_case_names_command_lines_headers_and_bare_tokens() {
        for line in [
            "clientSecret: 9f8e7d6c5b4a",
            "\"accessToken\": \"abc123def456\"",
            "apiToken=tok_51abcdef",
            "secretKey: wJalrXUtnFEMI/K7MDENG",
            "privateKey = MIIEvQIBADANBgkqhkiG",
            "config.apiKey: x7y8z9w0",
            "signing_key: 0a1b2c3d4e5f",
            "DB_PASS=hunter22",
            "SMTP_PASS: mailpass9",
            "dbPass=hunter22",
            "mysql --password hunter2 -h db",
            "tool login --api-token 'tok en'",
            "deploy --client-secret Zz9Yy8Xx7",
            "curl -u admin:s3cret https://example.com",
            "curl --user admin:hunter22 https://example.com",
            "curl --user=admin:hunter22 https://example.com",
            "Authorization: Basic dXNlcjpwYXNz",
            "authorization=Token 9944b09199c62bcf9418ad846dd0e4bbdfc6ee4b",
            "-H 'Authorization: Digest username=\"a\", response=\"6629fae49393a053\"'",
            "Authorization: 0123abcd4567efgh",
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "the token is ya29.a0AfH6SMBx3kQ9zXyZ-abcdefghijk",
        ] {
            assert!(is_secret_line(line), "{line}");
        }
        // Put together at run time, so the source holds no whole key for secret scanners to flag.
        let google = ["the key is AQ", ".", "Zz9Yy8Xx7Ww6Vv5Uu4Tt3Ss2Rr1Qq0Pp-_Oo"].concat();
        assert!(is_secret_line(&google), "{google}");
        assert!(!is_secret_line("see AQ.section-4 of the terms"));
        let sendgrid = [
            "SENDGRID_KEY SG.",
            "ngeVfQFYQlKU0ufo8x5d1A",
            ".",
            "TwL2iGABf9DHoTf-09kqeF8tAmbihYzrnopKc-1s5cr",
        ]
        .concat();
        assert!(is_secret_line(&sendgrid), "{sendgrid}");
    }

    #[test]
    fn keeps_prose_about_those_forms() {
        for line in [
            "Read the clientSecret from the vault, never from the repository.",
            "Set apiKey in your local config.",
            "maxTokens: 4096",
            "tokenCount: 12",
            "accessTokenTtl: 3600",
            "Second pass: tighten the copy",
            "- first_pass: done",
            "compass: north",
            "bypass=yes",
            "Pass --password to prompt for it.",
            "Use --token with care.",
            "Run it with --no-password ./setup.sh",
            "Use --password-stdin instead.",
            "curl -u asks for the password when you leave it out.",
            "docker run -u 1000:1000 image",
            "The Authorization header carries a Basic credential.",
            "Authorization: required",
            "Authorization: Basic credentials",
            "Authorization: Bearer $TOKEN",
            "JWTs start with eyJ, like eyJhbGciOiJIUzI1NiJ9 alone.",
            "SG.1 is the first section.",
            "See section 3.2.1 of the spec for v1.2.3.",
            "clientSecret: $CLIENT_SECRET",
            "DB_PASS=<set in .env>",
        ] {
            assert!(!is_secret_line(line), "{line}");
        }
    }

    #[test]
    fn keeps_sentences_that_say_how_a_secret_stands() {
        for line in [
            "Status of the token: unchanged",
            "Status of the token: unchanged.",
            "The password: still the one in the Keychain",
            "Rotate the secret: ask the person first",
            "token: none",
            "password: required",
            "The access token: expired yesterday",
        ] {
            assert!(!is_secret_line(line), "{line}");
        }
    }

    #[test]
    fn keeps_what_only_talks_about_secrets() {
        for line in [
            "Never write a password into the repository.",
            "The API key lives in the Keychain; ask the person.",
            "password: $DB_PASSWORD",
            "api_key = <your key>",
            "token: {{ secrets.TOKEN }}",
            "password = ****",
            "Use sk- keys only in .env.local, which git ignores.",
            "Deploy with `just deploy` from main.",
            "See https://example.com/docs:8080/path",
            "Run tests with pnpm test --maxWorkers=4",
            "The tokenizer: keep it.",
            "Bearer tokens go in the header.",
            "passwordless sign-in: on",
        ] {
            assert!(!is_secret_line(line), "{line}");
        }
    }

    #[test]
    fn names_the_first_secret_line() {
        let text = "Use pnpm.\npassword=hunter22\nok\nghp_0123456789abcdefghijABCDEFGHIJ";
        assert_eq!(secret_line(text), Some(2));
        assert_eq!(secret_line("nothing here\n"), None);
    }
}
