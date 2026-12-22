use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a new id. UUID v7 ids sort by creation time.
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl From<Uuid> for $name {
            fn from(uuid: Uuid) -> Self {
                Self(uuid)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Uuid::try_parse(text).map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0.hyphenated(), f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0.hyphenated())
            }
        }
    };
}

uuid_id!(
    /// Identifies an account.
    InstanceId
);
uuid_id!(
    /// Identifies a proxy server.
    ProxyId
);
uuid_id!(
    /// Identifies a shared folder.
    FolderId
);
uuid_id!(
    /// Identifies a registered SSH server.
    SshServerId
);
uuid_id!(
    /// Identifies a folder outside the data folder that holds accounts' Linux disks.
    DiskLocationId
);
uuid_id!(
    /// Identifies a terminal session. Never stored.
    SessionId
);
uuid_id!(
    /// Identifies a sign-in page Claude Code asked to open. Never stored.
    LoginRequestId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_text_and_json() {
        let id = InstanceId::generate();
        assert_eq!(id.to_string().parse::<InstanceId>().unwrap(), id);
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{id}\""));
        assert_eq!(serde_json::from_str::<InstanceId>(&json).unwrap(), id);
    }

    #[test]
    fn generated_ids_sort_by_creation_time() {
        let first = ProxyId::generate();
        let second = ProxyId::generate();
        assert!(first < second);
    }
}
