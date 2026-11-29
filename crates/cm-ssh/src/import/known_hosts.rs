//! `~/.ssh/known_hosts`: the key recorded for a host, plain or hashed (`|1|salt|hash`),
//! with `[host]:port` for other ports. Wildcard patterns and `@cert-authority` lines are
//! not used; a matching `@revoked` line means no key at all.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

use crate::keys::HostKey;

const MAX_FILE: u64 = 16 * 1024 * 1024;

/// Host key algorithms in the order russh asks for them: the key the server will present
/// when it has several.
const PREFERENCE: &[&str] = &[
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "rsa-sha2-512",
    "ssh-rsa",
];

/// The key `~/.ssh/known_hosts` holds for `host:port`, when exactly one matches for the
/// algorithm the server will use.
pub fn known_host_key(home: &Path, host: &str, port: u16) -> Option<HostKey> {
    let path = home.join(".ssh").join("known_hosts");
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.len() > MAX_FILE {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    find(&text, host, port)
}

fn find(text: &str, host: &str, port: u16) -> Option<HostKey> {
    let name = if port == 22 {
        host.to_ascii_lowercase()
    } else {
        format!("[{}]:{port}", host.to_ascii_lowercase())
    };
    let mut keys: Vec<HostKey> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_ascii_whitespace();
        let mut first = fields.next()?;
        let mut is_revoked = false;
        if first.starts_with('@') {
            match first {
                "@revoked" => is_revoked = true,
                _ => continue,
            }
            let Some(next) = fields.next() else { continue };
            first = next;
        }
        if !matches_host(first, &name) {
            continue;
        }
        if is_revoked {
            return None;
        }
        let (Some(algorithm), Some(data)) = (fields.next(), fields.next()) else {
            continue;
        };
        let Ok(key) = HostKey::parse_openssh(&format!("{algorithm} {data}")) else {
            continue;
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for algorithm in PREFERENCE {
        let mut of_kind = keys.iter().filter(|key| key.algorithm() == *algorithm);
        if let Some(key) = of_kind.next() {
            // Two different keys of one kind: we cannot tell which is right.
            return of_kind.next().is_none().then(|| key.clone());
        }
    }
    None
}

fn matches_host(patterns: &str, name: &str) -> bool {
    if let Some(hashed) = patterns.strip_prefix("|1|") {
        return matches_hashed(hashed, name);
    }
    let mut is_match = false;
    for pattern in patterns.split(',') {
        if pattern.contains(['*', '?']) {
            continue;
        }
        if let Some(negated) = pattern.strip_prefix('!') {
            if negated.eq_ignore_ascii_case(name) {
                return false;
            }
        } else if pattern.eq_ignore_ascii_case(name) {
            is_match = true;
        }
    }
    is_match
}

fn matches_hashed(hashed: &str, name: &str) -> bool {
    let Some((salt, hash)) = hashed.split_once('|') else {
        return false;
    };
    let (Ok(salt), Ok(hash)) = (STANDARD.decode(salt), STANDARD.decode(hash)) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&salt) else {
        return false;
    };
    mac.update(name.as_bytes());
    mac.verify_slice(&hash).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_line() -> (String, HostKey) {
        let line = crate::keys::public_key_line(&crate::keys::generate_ed25519(), "c");
        let key = HostKey::parse_openssh(&line).unwrap();
        (key.to_openssh(), key)
    }

    fn hashed(name: &str) -> String {
        let salt = [7u8; 20];
        let mut mac = Hmac::<Sha1>::new_from_slice(&salt).unwrap();
        mac.update(name.as_bytes());
        format!(
            "|1|{}|{}",
            STANDARD.encode(salt),
            STANDARD.encode(mac.finalize().into_bytes())
        )
    }

    #[test]
    fn finds_plain_hashed_and_ported_entries() {
        let (a, key_a) = key_line();
        let (b, key_b) = key_line();
        let text = format!(
            "# comment\nother.example,web.example {a}\n{} {b}\n[web.example]:2222 {b}\n*.example {a}\n",
            hashed("db.example")
        );
        assert_eq!(find(&text, "web.example", 22), Some(key_a));
        assert_eq!(
            find(&text, "WEB.example", 22).map(|k| k.fingerprint()),
            find(&text, "web.example", 22).map(|k| k.fingerprint())
        );
        assert_eq!(find(&text, "db.example", 22), Some(key_b.clone()));
        assert_eq!(find(&text, "web.example", 2222), Some(key_b));
        assert_eq!(
            find(&text, "nothing.example", 22),
            None,
            "wildcards are not used"
        );
    }

    #[test]
    fn ambiguous_revoked_and_negated_entries_give_nothing() {
        let (a, _) = key_line();
        let (b, _) = key_line();
        assert_eq!(find(&format!("h {a}\nh {b}\n"), "h", 22), None);
        assert_eq!(find(&format!("h {a}\n@revoked h {b}\n"), "h", 22), None);
        assert!(find(&format!("@cert-authority h {b}\nh {a}\n"), "h", 22).is_some());
        assert_eq!(find(&format!("h,!h {a}\n"), "h", 22), None);
    }
}
