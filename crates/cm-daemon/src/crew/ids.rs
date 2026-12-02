//! Ids of the crew's things: a letter and five lowercase letters or digits; and tokens.

use cm_proto::ApiError;

const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const TOKEN_BYTES: usize = 16;

/// A new id that starts with `prefix` and that `is_taken` does not know.
pub(super) fn short(prefix: u8, is_taken: impl Fn(&str) -> bool) -> Result<String, ApiError> {
    (0..64)
        .find_map(|_| {
            let mut random = [0_u8; 5];
            getrandom::fill(&mut random).ok()?;
            let id: String = std::iter::once(char::from(prefix))
                .chain(
                    random
                        .iter()
                        .map(|byte| char::from(CHARACTERS[usize::from(*byte) % CHARACTERS.len()])),
                )
                .collect();
            (!is_taken(&id)).then_some(id)
        })
        .ok_or_else(|| ApiError::internal("could not make an id"))
}

/// `k` and 32 lowercase hex digits from the system's randomness; `None` without it: a secret
/// is never made up otherwise.
pub(super) fn token() -> Option<String> {
    let mut random = [0_u8; TOKEN_BYTES];
    getrandom::fill(&mut random).ok()?;
    let digits: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!("k{digits}"))
}

/// Compares secrets without saying where they differ.
pub(super) fn is_same_secret(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0_u8, |differs, (left, right)| differs | (left ^ right))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_protocols_and_tokens_are_long() {
        assert!(cm_proto::is_crew_task_id(&short(b't', |_| false).unwrap()));
        assert!(cm_proto::is_crew_member_id(
            &short(b'm', |_| false).unwrap()
        ));
        assert!(short(b't', |_| true).is_err());
        let token = token().unwrap();
        assert_eq!(token.len(), 33);
        assert!(is_same_secret(&token, &token.clone()));
        assert!(!is_same_secret(&token, "k"));
        assert!(!is_same_secret("", "k"));
    }
}
