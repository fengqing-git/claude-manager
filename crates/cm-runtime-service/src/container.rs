use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum GuestKind {
    Linux,
}
impl GuestKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
        }
    }
}

pub fn name(user_sid: &str, account: Uuid, kind: GuestKind) -> String {
    cm_platform::account_guest_name(
        user_sid,
        account,
        match kind {
            GuestKind::Linux => cm_platform::AccountGuestKind::Linux,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domains_accounts_and_users_are_separate() {
        let account = Uuid::from_u128(1);
        let name = name("S-1-5-21-1", account, GuestKind::Linux);
        assert_ne!(name, super::name("S-1-5-21-2", account, GuestKind::Linux));
        assert_ne!(
            name,
            super::name("S-1-5-21-1", Uuid::from_u128(2), GuestKind::Linux)
        );
    }
}
