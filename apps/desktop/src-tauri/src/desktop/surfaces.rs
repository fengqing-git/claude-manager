//! The windows of a session as Linux describes them: toplevels, each a native window here, and
//! popups (menus, tooltips, dropdowns) drawn inside their toplevel's page. Linux places a popup
//! relative to its parent; the page gets it relative to the toplevel.

use std::collections::BTreeMap;

use cm_desktop_wire::{MAX_BUFFER_SIDE, MAX_WINDOWS, Role, WindowId};

use super::violation::Violation;

/// How far from its parent's corner a popup or a caret may sit, either way, in logical pixels.
pub(super) const MAX_OFFSET: i32 = 2 * MAX_BUFFER_SIDE as i32;
/// Toplevels of a Claude Desktop session at once: each is a native window with a web view of
/// its own.
pub(super) const MAX_TOPLEVELS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Geometry {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: u32,
    pub(super) height: u32,
}

#[derive(Debug)]
pub(super) struct Surface {
    pub(super) role: Role,
    pub(super) parent: Option<WindowId>,
    pub(super) root: WindowId,
    /// Relative to the parent; 0, 0 for a toplevel.
    pub(super) geometry: Geometry,
    /// When it appeared, so parents always come before their popups.
    order: u64,
}

/// What a `window` message changed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    NewToplevel,
    Toplevel,
    NewPopup,
    Popup,
}

#[derive(Debug)]
pub(super) struct Surfaces {
    by_id: BTreeMap<WindowId, Surface>,
    next_order: u64,
    /// The highest id so far: a new window takes a higher one, so an id is never used again.
    newest: Option<WindowId>,
    /// Toplevels at once; one more ends the session.
    max_toplevels: usize,
}

impl Default for Surfaces {
    fn default() -> Self {
        Self::with_max_toplevels(MAX_TOPLEVELS)
    }
}

impl Surfaces {
    pub(super) fn with_max_toplevels(max_toplevels: usize) -> Self {
        Self {
            by_id: BTreeMap::new(),
            next_order: 0,
            newest: None,
            max_toplevels,
        }
    }

    pub(super) fn get(&self, id: WindowId) -> Option<&Surface> {
        self.by_id.get(&id)
    }

    pub(super) fn root_of(&self, id: WindowId) -> Option<WindowId> {
        self.by_id.get(&id).map(|surface| surface.root)
    }

    pub(super) fn is_new(&self, id: WindowId) -> bool {
        !self.by_id.contains_key(&id)
    }

    /// Applies a `window` message. A surface keeps its role and parent for life, so the tree
    /// can never loop, and a new one has an id higher than any before, so nothing that belonged
    /// to a closed one can be taken for it.
    pub(super) fn update(
        &mut self,
        id: WindowId,
        role: Role,
        parent: Option<WindowId>,
        geometry: Geometry,
    ) -> Result<Change, Violation> {
        if let Some(surface) = self.by_id.get_mut(&id) {
            if surface.role != role || surface.parent != parent {
                return Err(Violation::Rule("a window changed its role or parent"));
            }
            surface.geometry = match role {
                Role::Toplevel => Geometry {
                    x: 0,
                    y: 0,
                    ..geometry
                },
                Role::Popup => check_offset(geometry)?,
            };
            return Ok(match role {
                Role::Toplevel => Change::Toplevel,
                Role::Popup => Change::Popup,
            });
        }
        if self.newest.is_some_and(|newest| id <= newest) {
            return Err(Violation::Rule("a window id used again"));
        }
        if self.by_id.len() >= MAX_WINDOWS {
            return Err(Violation::Rule("too many windows"));
        }
        let toplevels = self
            .by_id
            .values()
            .filter(|surface| surface.role == Role::Toplevel)
            .count();
        if role == Role::Toplevel && toplevels >= self.max_toplevels {
            return Err(Violation::Rule("too many toplevel windows"));
        }
        let (root, geometry) = match (role, parent) {
            (Role::Toplevel, None) => (
                id,
                Geometry {
                    x: 0,
                    y: 0,
                    ..geometry
                },
            ),
            (Role::Popup, Some(parent)) => {
                let root = self
                    .root_of(parent)
                    .ok_or(Violation::Rule("a popup of an unknown window"))?;
                (root, check_offset(geometry)?)
            }
            (Role::Toplevel, Some(_)) => return Err(Violation::Rule("a toplevel with a parent")),
            (Role::Popup, None) => return Err(Violation::Rule("a popup without a parent")),
        };
        let order = self.next_order;
        self.next_order += 1;
        self.newest = Some(id);
        self.by_id.insert(
            id,
            Surface {
                role,
                parent,
                root,
                geometry,
                order,
            },
        );
        Ok(match role {
            Role::Toplevel => Change::NewToplevel,
            Role::Popup => Change::NewPopup,
        })
    }

    /// Removes the surface and every popup under it; their ids, parents first.
    pub(super) fn remove(&mut self, id: WindowId) -> Vec<WindowId> {
        let removed = self.subtree(id);
        for gone in &removed {
            self.by_id.remove(gone);
        }
        removed
    }

    /// The surface and every popup under it, parents first.
    pub(super) fn subtree(&self, id: WindowId) -> Vec<WindowId> {
        if !self.by_id.contains_key(&id) {
            return Vec::new();
        }
        let mut members = vec![id];
        let mut ordered: Vec<(&WindowId, &Surface)> = self.by_id.iter().collect();
        ordered.sort_by_key(|(_, surface)| surface.order);
        // Parents appear before their popups, so one pass in that order finds them all.
        for (child, surface) in ordered {
            if surface
                .parent
                .is_some_and(|parent| members.contains(&parent))
                && !members.contains(child)
            {
                members.push(*child);
            }
        }
        members
    }

    /// Where the surface sits relative to its toplevel.
    pub(super) fn offset(&self, id: WindowId) -> (i32, i32) {
        let (mut x, mut y) = (0i64, 0i64);
        let mut next = Some(id);
        while let Some(current) = next {
            let Some(surface) = self.by_id.get(&current) else {
                break;
            };
            x += i64::from(surface.geometry.x);
            y += i64::from(surface.geometry.y);
            next = surface.parent;
        }
        (clamp(x), clamp(y))
    }
}

fn check_offset(geometry: Geometry) -> Result<Geometry, Violation> {
    if geometry.x.abs() > MAX_OFFSET || geometry.y.abs() > MAX_OFFSET {
        return Err(Violation::Rule("a popup far outside its parent"));
    }
    Ok(geometry)
}

fn clamp(value: i64) -> i32 {
    i32::try_from(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Geometry {
        Geometry {
            x,
            y,
            width: 10,
            height: 10,
        }
    }

    #[test]
    fn places_nested_popups_relative_to_their_toplevel() {
        let mut surfaces = Surfaces::default();
        assert_eq!(
            surfaces.update(1, Role::Toplevel, None, at(5, 5)).unwrap(),
            Change::NewToplevel
        );
        assert_eq!(
            surfaces.get(1).unwrap().geometry.x,
            0,
            "a toplevel sits at 0, 0"
        );
        surfaces
            .update(2, Role::Popup, Some(1), at(10, 20))
            .unwrap();
        surfaces.update(3, Role::Popup, Some(2), at(-4, 6)).unwrap();
        assert_eq!(surfaces.offset(3), (6, 26));
        assert_eq!(surfaces.root_of(3), Some(1));
        assert_eq!(surfaces.subtree(1), [1, 2, 3]);
    }

    #[test]
    fn removes_a_popup_with_the_popups_under_it() {
        let mut surfaces = Surfaces::default();
        surfaces.update(1, Role::Toplevel, None, at(0, 0)).unwrap();
        surfaces.update(4, Role::Popup, Some(1), at(0, 0)).unwrap();
        surfaces.update(9, Role::Popup, Some(4), at(0, 0)).unwrap();
        surfaces.update(12, Role::Popup, Some(1), at(0, 0)).unwrap();
        assert_eq!(surfaces.remove(4), [4, 9]);
        assert_eq!(surfaces.subtree(1), [1, 12]);
        assert!(surfaces.remove(4).is_empty());
    }

    #[test]
    fn refuses_trees_linux_cannot_have() {
        let mut surfaces = Surfaces::default();
        assert!(surfaces.update(2, Role::Popup, Some(1), at(0, 0)).is_err());
        assert!(surfaces.update(1, Role::Popup, None, at(0, 0)).is_err());
        assert!(
            surfaces
                .update(1, Role::Toplevel, Some(7), at(0, 0))
                .is_err()
        );
        surfaces.update(1, Role::Toplevel, None, at(0, 0)).unwrap();
        surfaces.update(2, Role::Popup, Some(1), at(0, 0)).unwrap();
        assert!(surfaces.update(1, Role::Popup, Some(2), at(0, 0)).is_err());
        assert!(surfaces.update(2, Role::Popup, Some(2), at(0, 0)).is_err());
        assert!(
            surfaces
                .update(3, Role::Popup, Some(1), at(MAX_OFFSET + 1, 0))
                .is_err()
        );
    }

    #[test]
    fn caps_the_windows_of_a_session() {
        let mut surfaces = Surfaces::default();
        surfaces.update(0, Role::Toplevel, None, at(0, 0)).unwrap();
        for id in 1..u32::try_from(MAX_WINDOWS).unwrap() {
            surfaces.update(id, Role::Popup, Some(0), at(0, 0)).unwrap();
        }
        assert!(
            surfaces
                .update(1000, Role::Toplevel, None, at(0, 0))
                .is_err()
        );
        assert!(
            surfaces.update(5, Role::Popup, Some(0), at(1, 1)).is_ok(),
            "an update"
        );
    }
}
