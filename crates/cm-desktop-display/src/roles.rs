//! Which role a `wl_surface` may take. A role stays with the surface while its role object
//! lives; once that object is gone the surface may take a role again (Chromium reuses
//! surfaces: a menu's surface may come back as another popup or as a toplevel).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoleKind {
    /// No role, or the role object is gone.
    Free,
    /// A pointer image; it has no role object and keeps the role.
    Cursor,
    /// A live `wl_subsurface`.
    Subsurface,
    /// A live `xdg_surface` (with or without its toplevel or popup yet).
    Xdg,
}

pub(crate) fn may_take(current: RoleKind, wanted: RoleKind) -> bool {
    match current {
        RoleKind::Free => true,
        RoleKind::Cursor => wanted == RoleKind::Cursor,
        RoleKind::Subsurface | RoleKind::Xdg => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A surface's life: the kind it has after each step, as the compositor tracks it.
    struct Surface {
        kind: RoleKind,
    }

    impl Surface {
        fn take(&mut self, wanted: RoleKind) -> bool {
            let is_allowed = may_take(self.kind, wanted);
            if is_allowed {
                self.kind = wanted;
            }
            is_allowed
        }

        fn drop_role_object(&mut self) {
            if self.kind != RoleKind::Cursor {
                self.kind = RoleKind::Free;
            }
        }
    }

    #[test]
    fn a_menu_surface_comes_back_as_another_popup_or_a_toplevel() {
        let mut surface = Surface {
            kind: RoleKind::Free,
        };
        assert!(surface.take(RoleKind::Xdg));
        surface.drop_role_object();
        assert!(surface.take(RoleKind::Xdg));
        surface.drop_role_object();
        assert!(surface.take(RoleKind::Xdg));
    }

    #[test]
    fn a_live_role_object_keeps_the_role() {
        let mut surface = Surface {
            kind: RoleKind::Free,
        };
        assert!(surface.take(RoleKind::Xdg));
        assert!(!surface.take(RoleKind::Xdg));
        assert!(!surface.take(RoleKind::Subsurface));
        assert!(!surface.take(RoleKind::Cursor));
    }

    #[test]
    fn a_subsurface_may_become_something_else_once_destroyed() {
        let mut surface = Surface {
            kind: RoleKind::Free,
        };
        assert!(surface.take(RoleKind::Subsurface));
        assert!(!surface.take(RoleKind::Xdg));
        surface.drop_role_object();
        assert!(surface.take(RoleKind::Xdg));
    }

    #[test]
    fn a_cursor_stays_a_cursor() {
        let mut surface = Surface {
            kind: RoleKind::Free,
        };
        assert!(surface.take(RoleKind::Cursor));
        assert!(surface.take(RoleKind::Cursor));
        surface.drop_role_object();
        assert!(!surface.take(RoleKind::Xdg));
        assert!(!surface.take(RoleKind::Subsurface));
    }
}
