use serde::{Deserialize, Serialize};

/// The macOS login a program runs in: its audit session. A program keeps the session it
/// started in, so one that outlived a login (the window server restarted and the person logged
/// in again) still names the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LoginSession {
    pub id: i32,
    /// A login at the screen, with a window server; not SSH or a background session.
    pub is_graphical: bool,
}

impl LoginSession {
    /// Whether a program in `self` belongs to another login at the screen than `current`.
    /// The window server turns such a program away, and AppKit then aborts it. Programs in a
    /// background or SSH session are not screen logins and are never told apart this way.
    pub fn is_other_screen_login(self, current: LoginSession) -> bool {
        self.is_graphical && current.is_graphical && self.id != current.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn login(id: i32, is_graphical: bool) -> LoginSession {
        LoginSession { id, is_graphical }
    }

    #[test]
    fn only_two_different_screen_logins_are_other_logins() {
        assert!(login(100, true).is_other_screen_login(login(200, true)));
        assert!(!login(100, true).is_other_screen_login(login(100, true)));
        // A background job or an SSH session reaches the window server of the current login.
        assert!(!login(100, false).is_other_screen_login(login(200, true)));
        assert!(!login(100, true).is_other_screen_login(login(200, false)));
    }

    #[test]
    fn wire_shape_is_camel_case() {
        assert_eq!(
            serde_json::to_value(login(7, true)).unwrap(),
            serde_json::json!({ "id": 7, "isGraphical": true })
        );
    }
}
