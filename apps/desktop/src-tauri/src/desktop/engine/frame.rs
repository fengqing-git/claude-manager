//! A frame from Linux: checked against its window, then shown, held for a page that is still
//! loading, or answered at once for a window nobody shows.

use cm_desktop_wire::{FrameRect, Role, ToGuest, WindowId};
use tokio::time::Instant;

use super::effects::Size;
use super::{DEFAULT_SIZE, Effect, Engine};
use crate::desktop::frames;
use crate::desktop::scale::Scale;
use crate::desktop::violation::Violation;

/// A buffer may exceed its window by this much, in logical pixels, for rounding.
const FRAME_SLACK: u32 = 1;

impl Engine {
    pub(super) fn frame(
        &mut self,
        id: WindowId,
        serial: u64,
        (scale, scale_120, width, height): (u32, Option<u32>, u32, u32),
        rects: &[FrameRect],
        payload: &[u8],
        now: Instant,
    ) -> Result<(), Violation> {
        let surface = self
            .surfaces
            .get(id)
            .ok_or(Violation::Rule("a frame of an unknown window"))?;
        let root = surface.root;
        if self.frames.is_full(id) {
            return Err(Violation::Rule("more frames than may wait to be drawn"));
        }
        if scale_120.is_some() && !self.told_scale_120 {
            return Err(Violation::Rule("a scale Linux was never told"));
        }
        let exact = Scale::of_frame(scale, scale_120);
        let (logical_width, logical_height) = self.frame_bounds(id);
        let bound = |logical: u32| exact.buffer_side(logical.saturating_add(FRAME_SLACK));
        if scale > self.max_scale
            || u64::from(width) > bound(logical_width)
            || u64::from(height) > bound(logical_height)
        {
            return Err(Violation::Rule("a frame larger than its window"));
        }
        frames::check_blocks(rects, payload).map_err(Violation::Rule)?;
        if self
            .toplevels
            .get(&root)
            .is_some_and(|state| state.is_abandoned)
        {
            // Nobody shows it; Linux goes on.
            self.guest(ToGuest::FrameDone { id, serial });
            return Ok(());
        }
        if !self.frames.takes(id, width, height, rects) {
            // Part of a surface whose reloaded page has nothing yet.
            self.guest(ToGuest::FrameDone { id, serial });
            return Ok(());
        }
        let size = (exact, width, height);
        let packed = frames::pack(id, serial, size, rects, payload);
        if self.is_attached(root) {
            self.flush_surfaces(root);
            self.frames
                .shown(id, serial, packed.bytes.len(), now)
                .map_err(Violation::Rule)?;
            let pixels = rects
                .iter()
                .map(|rect| u64::from(rect.width) * u64::from(rect.height))
                .sum();
            let buffer = (id == root).then_some(size);
            self.stats
                .arrived(root, (id, serial), (payload.len(), pixels), buffer, now);
            self.effects.push(Effect::Frame(root, id, packed.bytes));
        } else {
            self.frames.hold(packed).map_err(Violation::Rule)?;
        }
        Ok(())
    }

    /// The most a surface's buffer may cover, in logical pixels: its geometry, or for a
    /// toplevel also the size this computer configured (Linux may draw that first).
    fn frame_bounds(&self, id: WindowId) -> Size {
        let Some(surface) = self.surfaces.get(id) else {
            return (0, 0);
        };
        let geometry = surface.geometry;
        let mut bounds = (geometry.width, geometry.height);
        if surface.role == Role::Toplevel {
            if geometry.width == 0 || geometry.height == 0 {
                bounds = DEFAULT_SIZE;
            }
            if let Some(configured) = self.toplevels.get(&id).and_then(|state| state.configured) {
                bounds = (
                    bounds.0.max(configured.width),
                    bounds.1.max(configured.height),
                );
            }
        }
        bounds
    }
}
