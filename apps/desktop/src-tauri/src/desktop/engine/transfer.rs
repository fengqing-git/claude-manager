//! Pastes and drops on this computer's side: the clipboard offer and the paste keystroke, and
//! the files dragged over a window, located on the surface under the pointer.

use cm_desktop_wire::{ClipboardItem, FileRef, Role, ToGuest, WindowId, encode};
use cm_proto::ApiError;
use tokio::time::Instant;

use super::{Effect, Engine};
use crate::desktop::input::{self, KEY_LEFT_CTRL, KEY_RIGHT_CTRL};

/// Where a drop lands: a surface and the point on it, in its logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::desktop) struct DropTarget {
    pub(in crate::desktop) toplevel: WindowId,
    pub(in crate::desktop) id: WindowId,
    pub(in crate::desktop) x: f64,
    pub(in crate::desktop) y: f64,
}

impl Engine {
    /// The person pasted into a toplevel; files that had to be sent already were.
    pub(in crate::desktop) fn paste(
        &mut self,
        toplevel: WindowId,
        items: Vec<ClipboardItem>,
        payload: &[u8],
        files: Vec<FileRef>,
        now: Instant,
    ) -> Result<(), ApiError> {
        if !self.toplevels.contains_key(&toplevel) {
            return Err(ApiError::not_found("desktop window", toplevel));
        }
        // Encoded first: an offer that does not encode is never followed by the keystroke.
        let offer = ToGuest::ClipboardOffer { items, files };
        let encoded = offer
            .validate()
            .and_then(|()| offer.validate_payload(payload.len()))
            .and_then(|()| encode(&offer, payload))
            .map_err(|_| ApiError::invalid_request("the clipboard can't be pasted"))?;
        self.touched(toplevel, now);
        self.newest_copy.pasted_over();
        self.effects.push(Effect::Encoded(encoded));
        self.type_paste(false);
        Ok(())
    }

    /// `is_plain`: the text alone, without its formatting.
    pub(super) fn type_paste(&mut self, is_plain: bool) {
        let is_ctrl_down =
            self.keys_down.contains(&KEY_LEFT_CTRL) || self.keys_down.contains(&KEY_RIGHT_CTRL);
        for key in input::paste_keys(is_ctrl_down, is_plain) {
            self.guest(key);
        }
    }

    /// Something the person did in the window, such as a paste or a drop.
    pub(in crate::desktop) fn touched(&mut self, toplevel: WindowId, now: Instant) {
        self.intent.touch(now);
        if let Some(state) = self.toplevels.get_mut(&toplevel) {
            state.last_input = Some(now);
        }
    }

    /// Files entered a window at `x`, `y` of its content (the strip included), in logical
    /// pixels.
    pub(in crate::desktop) fn drag_enter(&mut self, toplevel: WindowId, x: f64, y: f64) {
        self.drag_leave();
        let Some(target) = self.target(toplevel, x, y) else {
            return;
        };
        self.drag = Some((toplevel, target.id));
        self.guest(ToGuest::DragEnter {
            id: target.id,
            x: target.x,
            y: target.y,
        });
    }

    pub(in crate::desktop) fn drag_over(&mut self, toplevel: WindowId, x: f64, y: f64) {
        let Some(target) = self.target(toplevel, x, y) else {
            return;
        };
        match self.drag {
            Some((dragged, id)) if dragged == toplevel && id == target.id => {
                self.guest(ToGuest::DragMotion {
                    id,
                    x: target.x,
                    y: target.y,
                });
            }
            _ => self.drag_enter(toplevel, x, y),
        }
    }

    pub(in crate::desktop) fn drag_leave(&mut self) {
        if let Some((_, id)) = self.drag.take() {
            self.guest(ToGuest::DragLeave { id });
        }
    }

    /// Files were dropped there; where they land, while their files go to Linux.
    pub(in crate::desktop) fn drop_at(
        &mut self,
        toplevel: WindowId,
        x: f64,
        y: f64,
        now: Instant,
    ) -> Option<DropTarget> {
        let target = self.target(toplevel, x, y)?;
        if self.drag.is_none_or(|(_, id)| id != target.id) {
            self.drag_enter(toplevel, x, y);
        }
        self.touched(toplevel, now);
        Some(target)
    }

    /// The dropped files arrived (or could not go): the drop lands, or the drag ends.
    pub(in crate::desktop) fn dropped(&mut self, target: DropTarget, files: Option<Vec<FileRef>>) {
        let is_there = self.surfaces.root_of(target.id) == Some(target.toplevel)
            && self
                .toplevels
                .get(&target.toplevel)
                .is_some_and(|state| !state.is_abandoned);
        if self.drag.is_some_and(|(_, id)| id == target.id) {
            self.drag = None;
        }
        match files {
            Some(files) if is_there => self.guest(ToGuest::DragDrop {
                id: target.id,
                x: target.x,
                y: target.y,
                files,
            }),
            _ if is_there => self.guest(ToGuest::DragLeave { id: target.id }),
            _ => {}
        }
    }

    /// The surface under a point of a toplevel's content: its topmost popup there, or the
    /// toplevel; the point relative to it. `None` over the strip or outside Linux's window.
    fn target(&self, toplevel: WindowId, x: f64, y: f64) -> Option<DropTarget> {
        let state = self
            .toplevels
            .get(&toplevel)
            .filter(|state| !state.is_abandoned)?;
        let inset = state
            .configured
            .map_or(0, |configured| configured.top_inset);
        let (x, y) = (x, y - f64::from(inset));
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
            return None;
        }
        let members = self.surfaces.subtree(toplevel);
        for id in members.iter().rev() {
            let Some(surface) = self.surfaces.get(*id) else {
                continue;
            };
            if surface.role != Role::Popup {
                continue;
            }
            let (left, top) = self.surfaces.offset(*id);
            let (left, top) = (f64::from(left), f64::from(top));
            let (width, height) = (
                f64::from(surface.geometry.width),
                f64::from(surface.geometry.height),
            );
            if x >= left && y >= top && x < left + width && y < top + height {
                return Some(DropTarget {
                    toplevel,
                    id: *id,
                    x: x - left,
                    y: y - top,
                });
            }
        }
        Some(DropTarget {
            toplevel,
            id: toplevel,
            x,
            y,
        })
    }
}

impl Engine {
    /// Whether the toplevel is shown here, so a paste or drop into it can go on.
    pub(in crate::desktop) fn is_open(&self, toplevel: WindowId) -> bool {
        self.toplevels
            .get(&toplevel)
            .is_some_and(|state| !state.is_abandoned)
    }
}
