//! Files dragged onto a window on this computer arrive as a Wayland drag this process makes:
//! enter, motion and leave while the person drags, drop when they let go. The app reads the
//! URI list as soon as the drag enters (Chromium does); the list is only known at the drop, so
//! those reads wait for it.

use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::Duration;

use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::FileRef;
use wayland_server::protocol::wl_data_device::WlDataDevice;
use wayland_server::protocol::wl_data_device_manager::DndAction;
use wayland_server::protocol::wl_data_offer::WlDataOffer;
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{Resource, WEnum};

use crate::linux::clipboard::{OfferData, serve};
use crate::linux::state::{State, now_ms, trace};
use crate::linux::window::WindowKey;
use crate::offer::{GNOME_FILES, Offer, URI_LIST};

/// Reads waiting for the drop, at most.
const MAX_WAITING_READS: usize = 16;
/// From the data to the drop.
const DROP_DELAY: Duration = Duration::from_millis(240);
/// A drop the app never finishes is forgotten after this.
const FINISH_TIMEOUT: Duration = Duration::from_secs(30);

struct Target {
    window: WindowKey,
    surface: WlSurface,
    devices: Vec<WlDataDevice>,
    /// The last position on the surface.
    position: (f64, f64),
}

#[derive(Default)]
pub(crate) struct Drag {
    id: u64,
    target: Option<Target>,
    waiting: Vec<(String, OwnedFd)>,
    dropped: Option<Arc<Offer>>,
}

impl Drag {
    /// Pointer events wait while files are dragged over a window.
    pub fn is_over_window(&self) -> bool {
        self.target.is_some() && self.dropped.is_none()
    }
}

impl State {
    pub fn drag_enter(&mut self, key: WindowKey, x: f64, y: f64) {
        self.drag_leave_target();
        self.drag.id += 1;
        self.drag.waiting.clear();
        self.drag.dropped = None;
        self.end_pointer_focus();
        let Some((surface, local_x, local_y)) = self.hit_test(key, x, y) else {
            return;
        };
        let devices: Vec<WlDataDevice> = self
            .clipboard
            .devices
            .iter()
            .filter(|device| device.id().same_client_as(&surface.id()))
            .cloned()
            .collect();
        let serial = self.next_serial();
        for device in &devices {
            let Some(client) = device.client() else {
                continue;
            };
            let Ok(offer) = client.create_resource::<WlDataOffer, OfferData, State>(
                &self.handle,
                device.version(),
                OfferData::Drag(self.drag.id),
            ) else {
                continue;
            };
            device.data_offer(&offer);
            offer.offer(URI_LIST.to_owned());
            offer.offer(GNOME_FILES.to_owned());
            if offer.version() >= 3 {
                offer.source_actions(DndAction::Copy);
            }
            device.enter(serial, &surface, local_x, local_y, Some(&offer));
        }
        self.drag.target = Some(Target {
            window: key,
            surface,
            devices,
            position: (local_x, local_y),
        });
    }

    pub fn drag_motion(&mut self, key: WindowKey, x: f64, y: f64) {
        let Some(target) = &self.drag.target else {
            self.drag_enter(key, x, y);
            return;
        };
        if target.window != key {
            self.drag_enter(key, x, y);
            return;
        }
        let Some((surface, local_x, local_y)) = self.hit_test(key, x, y) else {
            return;
        };
        if surface.id() != target.surface.id() {
            self.drag_enter(key, x, y);
            return;
        }
        let time = now_ms();
        for device in &target.devices {
            device.motion(time, local_x, local_y);
        }
        if let Some(target) = self.drag.target.as_mut() {
            target.position = (local_x, local_y);
        }
    }

    pub fn drag_leave(&mut self, key: WindowKey) {
        if self
            .drag
            .target
            .as_ref()
            .is_some_and(|target| target.window == key)
            && self.drag.dropped.is_none()
        {
            self.drag_leave_target();
        }
    }

    /// The files go to the app: waiting reads get the list, then the drop.
    pub fn drag_drop(&mut self, key: WindowKey, x: f64, y: f64, files: &[FileRef]) {
        self.drag_motion(key, x, y);
        let paths = self.resolve_files(files);
        if paths.is_empty() || self.drag.target.is_none() {
            self.drag_leave_target();
            return;
        }
        let offer = Arc::new(Offer::build(Vec::new(), &paths));
        for (mime, fd) in std::mem::take(&mut self.drag.waiting) {
            trace(&format!("the app reads {mime} from a drop"));
            serve(
                offer.get(&mime).unwrap_or_else(|| Arc::from(Vec::new())),
                fd,
            );
        }
        self.drag.dropped = Some(offer);
        trace(&format!("the app is given a drop of {} files", paths.len()));
        // The app learns what is dragged only now; let its page answer a motion or two before
        // the drop, or Chromium drops onto a page that has not accepted the drag yet.
        let drag = self.drag.id;
        let _ = self.loop_handle.insert_source(
            Timer::from_duration(DROP_DELAY / 2),
            move |_, _, state: &mut State| {
                state.drag_nudge(drag);
                TimeoutAction::Drop
            },
        );
        let _ = self.loop_handle.insert_source(
            Timer::from_duration(DROP_DELAY),
            move |_, _, state: &mut State| {
                state.drag_release(drag);
                TimeoutAction::Drop
            },
        );
        let _ = self.loop_handle.insert_source(
            Timer::from_duration(FINISH_TIMEOUT),
            move |_, _, state: &mut State| {
                state.drag_finished(drag);
                TimeoutAction::Drop
            },
        );
    }

    fn drag_nudge(&mut self, drag: u64) {
        if drag != self.drag.id {
            return;
        }
        if let Some(target) = &self.drag.target {
            let time = now_ms();
            for device in &target.devices {
                device.motion(time, target.position.0, target.position.1);
            }
        }
    }

    fn drag_release(&mut self, drag: u64) {
        if drag != self.drag.id {
            return;
        }
        self.drag_nudge(drag);
        if let Some(target) = &self.drag.target {
            for device in &target.devices {
                device.drop();
            }
        }
    }

    pub fn drag_receive(&mut self, drag: u64, mime: String, fd: OwnedFd) {
        if drag != self.drag.id {
            return;
        }
        match &self.drag.dropped {
            Some(offer) => serve(
                offer.get(&mime).unwrap_or_else(|| Arc::from(Vec::new())),
                fd,
            ),
            None if self.drag.waiting.len() < MAX_WAITING_READS => {
                self.drag.waiting.push((mime, fd))
            }
            None => {}
        }
    }

    /// Files are only ever copied.
    pub fn drag_actions(&mut self, offer: &WlDataOffer, actions: WEnum<DndAction>) {
        if offer.version() < 3 {
            return;
        }
        let is_copy = matches!(actions, WEnum::Value(actions) if actions.contains(DndAction::Copy));
        offer.action(if is_copy {
            DndAction::Copy
        } else {
            DndAction::None
        });
    }

    pub fn drag_finished(&mut self, drag: u64) {
        if drag == self.drag.id && self.drag.dropped.is_some() {
            trace("the app finished the drop");
            self.drag.target = None;
            self.drag.dropped = None;
        }
    }

    fn drag_leave_target(&mut self) {
        // Reads that waited for a drop that never comes get nothing.
        self.drag.waiting.clear();
        if let Some(target) = self.drag.target.take()
            && self.drag.dropped.is_none()
        {
            for device in &target.devices {
                device.leave();
            }
        }
        self.drag.dropped = None;
    }
}
