//! Checks of what clients send for a server: its name, address, sign-in name and note, and
//! that its way there exists, never loops and stays short.

use std::collections::HashSet;

use cm_model::{Host, SshServerId};
use cm_proto::{ApiError, ErrorCode, MAX_SSH_NOTE};
use cm_store::{SshRouteRecord, SshServerRecord};

use crate::errors::api;

const MAX_NAME: usize = 64;
const MAX_USER: usize = 64;
/// Jump servers in front of a server, at most.
pub(super) const MAX_JUMPS: usize = 4;

/// 1–64 of `A-Z a-z 0-9 . _ -`.
pub(super) fn name(name: &str) -> Result<(), ApiError> {
    let invalid = |reason: &str| {
        ApiError::new(
            ErrorCode::SshServerNameInvalid,
            "an SSH server's name is 1 to 64 letters, digits, dots, underscores or hyphens",
        )
        .with_param("name", name.chars().take(80).collect::<String>())
        .with_param("reason", reason)
    };
    if name.is_empty() {
        return Err(invalid("empty"));
    }
    if name.len() > MAX_NAME {
        return Err(invalid("too_long"));
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(invalid("characters"));
    }
    Ok(())
}

/// The address as it is stored: a normalized domain or IP address.
pub(super) fn host(host: &str) -> Result<String, ApiError> {
    Ok(Host::parse(host).map_err(api)?.to_string())
}

pub(super) fn port(port: u16) -> Result<(), ApiError> {
    if port == 0 {
        return Err(ApiError::new(
            ErrorCode::InvalidPort,
            "the port must be between 1 and 65535",
        ));
    }
    Ok(())
}

/// 1–64 characters, without spaces or control characters.
pub(super) fn user(user: &str) -> Result<(), ApiError> {
    let count = user.chars().count();
    let is_valid = (1..=MAX_USER).contains(&count)
        && !user
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    if is_valid {
        Ok(())
    } else {
        Err(ApiError::invalid_request(
            "the user name must be 1 to 64 characters without spaces or control characters",
        )
        .with_param("field", "user"))
    }
}

pub(super) fn note(note: &str) -> Result<(), ApiError> {
    if note.chars().count() > MAX_SSH_NOTE {
        return Err(
            ApiError::invalid_request("the note is longer than 500 characters")
                .with_param("field", "note")
                .with_param("max", MAX_SSH_NOTE),
        );
    }
    Ok(())
}

/// `name` is free among `servers`, ignoring case and `except`.
pub(super) fn name_free(
    name: &str,
    servers: &[SshServerRecord],
    except: Option<SshServerId>,
) -> Result<(), ApiError> {
    let is_taken = servers
        .iter()
        .any(|server| Some(server.id) != except && server.name.eq_ignore_ascii_case(name));
    if is_taken {
        return Err(name_taken(name));
    }
    Ok(())
}

pub(super) fn name_taken(name: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NameTaken,
        format!("an SSH server named {name:?} already exists"),
    )
    .with_param("name", name)
}

/// The jump servers in front of `server`, nearest first, read from `servers` (where `server`
/// may be a new or changed one). Refuses a missing server, a loop and a chain longer than
/// [`MAX_JUMPS`].
pub(super) fn jumps<'a>(
    server: &'a SshServerRecord,
    servers: &'a [SshServerRecord],
) -> Result<Vec<&'a SshServerRecord>, ApiError> {
    let mut chain = Vec::new();
    let mut seen = HashSet::from([server.id]);
    let mut route = server.route;
    while let SshRouteRecord::Jump(via) = route {
        let Some(next) = servers.iter().find(|candidate| candidate.id == via) else {
            return Err(ApiError::not_found("SSH server", via));
        };
        if !seen.insert(next.id) {
            return Err(ApiError::invalid_request(format!(
                "connecting through {} would go round in a loop",
                next.name
            ))
            .with_param("field", "route"));
        }
        chain.push(next);
        if chain.len() > MAX_JUMPS {
            return Err(ApiError::invalid_request(format!(
                "a server can be reached through at most {MAX_JUMPS} jump servers"
            ))
            .with_param("field", "route")
            .with_param("max", MAX_JUMPS));
        }
        route = next.route;
    }
    Ok(chain)
}

/// Every server in `servers` still has a valid way there; for checking a change to one of
/// them, which also lengthens the chains of those behind it.
pub(super) fn all_routes(servers: &[SshServerRecord]) -> Result<(), ApiError> {
    for server in servers {
        jumps(server, servers)?;
    }
    Ok(())
}

/// The servers whose way there passes through `id`, `id` included.
pub(super) fn behind(id: SshServerId, servers: &[SshServerRecord]) -> Vec<SshServerId> {
    let passes = |server: &SshServerRecord| {
        let mut seen = HashSet::from([server.id]);
        let mut route = server.route;
        while let SshRouteRecord::Jump(via) = route {
            if via == id {
                return true;
            }
            let Some(next) = servers.iter().find(|candidate| candidate.id == via) else {
                return false;
            };
            if !seen.insert(next.id) {
                return false;
            }
            route = next.route;
        }
        false
    };
    servers
        .iter()
        .filter(|server| server.id == id || passes(server))
        .map(|server| server.id)
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use cm_store::SshAuthRecord;
    use jiff::Timestamp;

    use super::*;

    pub(crate) fn record(name: &str, route: SshRouteRecord) -> SshServerRecord {
        SshServerRecord {
            id: SshServerId::generate(),
            name: name.to_owned(),
            host: "example.com".to_owned(),
            port: 22,
            user: "deploy".to_owned(),
            auth: SshAuthRecord::Password,
            route,
            host_key: None,
            note: String::new(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn names_are_short_plain_words() {
        for good in ["prod-web", "db.1", "A_b", &"x".repeat(64)] {
            assert!(name(good).is_ok(), "{good}");
        }
        for (bad, reason) in [
            ("", "empty"),
            (&"x".repeat(65), "too_long"),
            ("two words", "characters"),
            ("café", "characters"),
            ("a/b", "characters"),
        ] {
            let error = name(bad).unwrap_err();
            assert_eq!(error.code, ErrorCode::SshServerNameInvalid);
            assert_eq!(error.param("reason"), Some(reason), "{bad}");
        }
    }

    #[test]
    fn names_are_unique_ignoring_case() {
        let servers = [record("Prod", SshRouteRecord::Direct)];
        let error = name_free("prod", &servers, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::NameTaken);
        assert!(name_free("prod", &servers, Some(servers[0].id)).is_ok());
        assert!(name_free("stage", &servers, None).is_ok());
    }

    #[test]
    fn addresses_ports_users_and_notes_are_checked() {
        assert_eq!(host(" Example.COM ").unwrap(), "example.com");
        assert_eq!(host("bad host").unwrap_err().code, ErrorCode::InvalidHost);
        assert_eq!(port(0).unwrap_err().code, ErrorCode::InvalidPort);
        assert!(port(65535).is_ok());
        assert!(user("deploy").is_ok());
        for bad in ["", "a b", "a\tb", "a\u{7}", &"u".repeat(65)] {
            assert!(user(bad).is_err(), "{bad:?}");
        }
        assert!(note(&"n".repeat(500)).is_ok());
        assert!(note(&"n".repeat(501)).is_err());
    }

    #[test]
    fn jump_chains_must_exist_never_loop_and_stay_short() {
        let mut first = record("a", SshRouteRecord::Direct);
        let second = record("b", SshRouteRecord::Jump(first.id));
        let third = record("c", SshRouteRecord::Jump(second.id));
        let servers = vec![first.clone(), second.clone(), third.clone()];
        let chain = jumps(&third, &servers).unwrap();
        assert_eq!(
            chain
                .iter()
                .map(|hop| hop.name.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        let missing = record("d", SshRouteRecord::Jump(SshServerId::generate()));
        assert_eq!(
            jumps(&missing, &servers).unwrap_err().code,
            ErrorCode::NotFound
        );
        first.route = SshRouteRecord::Jump(third.id);
        let looping = vec![first.clone(), second, third];
        assert!(
            jumps(&first, &looping)
                .unwrap_err()
                .message
                .contains("loop")
        );
        assert!(all_routes(&looping).is_err());

        let mut chain = vec![record("s0", SshRouteRecord::Direct)];
        for index in 1..=5 {
            let via = chain[index - 1].id;
            chain.push(record(&format!("s{index}"), SshRouteRecord::Jump(via)));
        }
        assert!(jumps(&chain[4], &chain).is_ok());
        assert!(jumps(&chain[5], &chain).is_err());
        assert_eq!(behind(chain[3].id, &chain).len(), 3);
    }
}
