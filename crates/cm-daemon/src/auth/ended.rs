//! Why the server ended this computer's sign-in, kept beside the sign-in until someone signs in
//! again, so the sign-in screen can say it after a restart too. Nothing secret: a reason and a
//! count of phones.

use std::path::Path;

use cm_proto::{SignInEndReason, SignInEnded};

use super::errors::ServerError;

const LIMIT: u64 = 1024;

/// The reason the server gave for ending the session.
pub(super) fn reason(why: &ServerError) -> SignInEndReason {
    let ServerError::Answer { code, params, .. } = why else {
        return SignInEndReason::Unknown;
    };
    match code.as_str() {
        "user_banned" => SignInEndReason::Banned,
        "unauthorized" => SignInEndReason::Expired,
        "session_revoked" => match params.get("reason").map(String::as_str) {
            Some("refresh_reuse") => SignInEndReason::RefreshReuse,
            Some("admin") => SignInEndReason::Admin,
            // The server names a removed device `removed` (its `device_removed` as stored).
            Some("removed" | "device_removed") => SignInEndReason::Removed,
            Some("banned") => SignInEndReason::Banned,
            _ => SignInEndReason::Unknown,
        },
        _ => SignInEndReason::Unknown,
    }
}

pub(super) fn load(path: &Path) -> Option<SignInEnded> {
    match super::files::read(path, LIMIT) {
        Ok(Some(bytes)) => serde_json::from_slice(&bytes).ok(),
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(%error, "could not read why the last sign-in ended");
            None
        }
    }
}

pub(super) fn save(path: &Path, ended: &SignInEnded) {
    let written = serde_json::to_vec(ended)
        .map_err(std::io::Error::other)
        .and_then(|bytes| super::files::write(path, &bytes));
    if let Err(error) = written {
        tracing::warn!(%error, "could not keep why the sign-in ended");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn answer(code: &str, reason: Option<&str>) -> ServerError {
        let params: BTreeMap<String, String> = reason
            .map(|reason| ("reason".to_owned(), reason.to_owned()))
            .into_iter()
            .collect();
        ServerError::Answer {
            status: 401,
            code: code.to_owned(),
            params,
        }
    }

    #[test]
    fn reads_the_reason_the_server_gives() {
        let cases = [
            (
                answer("session_revoked", Some("refresh_reuse")),
                SignInEndReason::RefreshReuse,
            ),
            (
                answer("session_revoked", Some("admin")),
                SignInEndReason::Admin,
            ),
            (
                answer("session_revoked", Some("removed")),
                SignInEndReason::Removed,
            ),
            (
                answer("session_revoked", Some("device_removed")),
                SignInEndReason::Removed,
            ),
            (
                answer("session_revoked", Some("banned")),
                SignInEndReason::Banned,
            ),
            (answer("user_banned", None), SignInEndReason::Banned),
            (answer("unauthorized", None), SignInEndReason::Expired),
            // An older server says nothing; a newer one may say what this version can't name.
            (answer("session_revoked", None), SignInEndReason::Unknown),
            (
                answer("session_revoked", Some("brand_new")),
                SignInEndReason::Unknown,
            ),
            // What the server says of sessions other than a computer's, or of one it ended
            // itself, reads as no reason here.
            (
                answer("session_revoked", Some("signed_in_again")),
                SignInEndReason::Unknown,
            ),
            (
                answer("session_revoked", Some("signed_out")),
                SignInEndReason::Unknown,
            ),
            (
                answer("session_revoked", Some("computer_signed_out")),
                SignInEndReason::Unknown,
            ),
            (
                ServerError::Unreachable("gone".into()),
                SignInEndReason::Unknown,
            ),
        ];
        for (why, wanted) in cases {
            assert_eq!(reason(&why), wanted, "{why:?}");
        }
    }

    #[test]
    fn is_kept_across_a_restart_and_a_damaged_file_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ended.json");
        assert_eq!(load(&path), None);
        let ended = SignInEnded {
            reason: SignInEndReason::RefreshReuse,
            phones: 2,
        };
        save(&path, &ended);
        assert_eq!(load(&path), Some(ended));
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(load(&path), None);
    }
}
