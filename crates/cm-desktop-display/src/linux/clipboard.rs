//! `wl_data_device_manager`: what the app copies goes to this computer (`copy_out`), what is
//! pasted on this computer becomes a selection this process serves, and files dragged onto a
//! window arrive as a drag this process makes (`dnd`).

use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex};

use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::wl_data_device::{self, WlDataDevice};
use wayland_server::protocol::wl_data_device_manager::{self, WlDataDeviceManager};
use wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_server::protocol::wl_data_source::{self, WlDataSource};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::{State, trace};
use crate::offer::Offer;

const MAX_TYPES: usize = 64;
const MAX_TYPE_LEN: usize = 256;

#[derive(Default)]
pub(crate) enum Selection {
    #[default]
    None,
    Client(WlDataSource),
    Host(Arc<Offer>),
}

#[derive(Default)]
pub(crate) struct Clipboard {
    pub devices: Vec<WlDataDevice>,
    selection: Selection,
    /// Bumped for every selection, so a slow read of an older one is dropped.
    pub generation: u64,
}

#[derive(Default)]
pub(crate) struct SourceData {
    types: Mutex<Vec<String>>,
}

impl SourceData {
    pub fn types(&self) -> Vec<String> {
        self.types
            .lock()
            .map(|types| types.clone())
            .unwrap_or_default()
    }
}

pub(crate) enum OfferData {
    Client(WlDataSource),
    Host(Arc<Offer>),
    /// Offered with a drag onto a window; the number tells which drag.
    Drag(u64),
}

impl GlobalDispatch<WlDataDeviceManager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlDataDeviceManager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                data_init.init(id, SourceData::default());
            }
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                let device = data_init.init(id, ());
                state.clipboard.devices.push(device.clone());
                if let Some(focus) = state.seat.keyboard_focus.as_ref().map(Resource::id)
                    && device.id().same_client_as(&focus)
                {
                    state.offer_selection(&focus);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, SourceData> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlDataSource,
        request: wl_data_source::Request,
        data: &SourceData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let wl_data_source::Request::Offer { mime_type } = request
            && mime_type.len() <= MAX_TYPE_LEN
            && let Ok(mut types) = data.types.lock()
            && types.len() < MAX_TYPES
        {
            types.push(mime_type);
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, source: &WlDataSource, _: &SourceData) {
        if matches!(&state.clipboard.selection, Selection::Client(current) if current.id() == source.id())
        {
            state.clipboard.selection = Selection::None;
            if let Some(focus) = state.seat.keyboard_focus.as_ref().map(Resource::id) {
                state.offer_selection(&focus);
            }
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlDataDevice,
        request: wl_data_device::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_data_device::Request::SetSelection { source, .. } => {
                state.set_client_selection(source)
            }
            // A drag inside the app is not shown on this computer: end it at once.
            wl_data_device::Request::StartDrag {
                source: Some(source),
                ..
            } => source.cancelled(),
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, device: &WlDataDevice, _: &()) {
        state
            .clipboard
            .devices
            .retain(|other| other.id() != device.id());
    }
}

impl Dispatch<WlDataOffer, OfferData> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        offer: &WlDataOffer,
        request: wl_data_offer::Request,
        data: &OfferData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match (request, data) {
            (wl_data_offer::Request::Receive { mime_type, fd }, OfferData::Client(source)) => {
                if source.is_alive() {
                    source.send(mime_type, fd.as_fd());
                }
            }
            (wl_data_offer::Request::Receive { mime_type, fd }, OfferData::Host(paste)) => {
                match paste.get(&mime_type) {
                    Some(bytes) => {
                        trace(&format!(
                            "the app reads {mime_type} ({} bytes) from a paste",
                            bytes.len()
                        ));
                        serve(bytes, fd);
                    }
                    None => drop(fd),
                }
            }
            (wl_data_offer::Request::Receive { mime_type, fd }, OfferData::Drag(drag)) => {
                state.drag_receive(*drag, mime_type, fd);
            }
            (wl_data_offer::Request::SetActions { dnd_actions, .. }, OfferData::Drag(_)) => {
                state.drag_actions(offer, dnd_actions);
            }
            (wl_data_offer::Request::Finish, OfferData::Drag(drag)) => state.drag_finished(*drag),
            _ => {}
        }
    }
}

/// Writes pasted or dropped bytes on a thread of its own: the reader may take its time.
pub(crate) fn serve(bytes: Arc<[u8]>, fd: OwnedFd) {
    let _ = rustix::fs::fcntl_setfl(&fd, rustix::fs::OFlags::empty());
    let spawned = std::thread::Builder::new()
        .name("clipboard-writer".into())
        .spawn(move || {
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(&bytes);
        });
    if spawned.is_err() {
        eprintln!("cm-desktop-display: could not serve pasted data");
    }
}

impl State {
    fn set_client_selection(&mut self, source: Option<WlDataSource>) {
        let previous = std::mem::take(&mut self.clipboard.selection);
        if let Selection::Client(old) = &previous
            && source.as_ref().is_none_or(|new| new.id() != old.id())
        {
            old.cancelled();
        }
        self.clipboard.generation += 1;
        if let Some(source) = source {
            self.read_for_host(&source);
            self.clipboard.selection = Selection::Client(source);
        }
        if let Some(focus) = self.seat.keyboard_focus.as_ref().map(Resource::id) {
            self.offer_selection(&focus);
        }
    }

    /// What is pasted on this computer, offered until the app copies something itself.
    pub fn set_host_selection(&mut self, paste: Offer) {
        if let Selection::Client(old) = &self.clipboard.selection {
            old.cancelled();
        }
        self.clipboard.generation += 1;
        self.clipboard.selection = Selection::Host(Arc::new(paste));
        if let Some(focus) = self.seat.keyboard_focus.as_ref().map(Resource::id) {
            self.offer_selection(&focus);
        }
    }

    /// Sends the current selection to the data devices of the client owning `focus`.
    pub fn offer_selection(&mut self, focus: &ObjectId) {
        let devices: Vec<WlDataDevice> = self
            .clipboard
            .devices
            .iter()
            .filter(|device| device.id().same_client_as(focus))
            .cloned()
            .collect();
        for device in devices {
            let Some(client) = device.client() else {
                continue;
            };
            let (data, types) = match &self.clipboard.selection {
                Selection::None => {
                    device.selection(None);
                    continue;
                }
                Selection::Client(source) => {
                    let types = source
                        .data::<SourceData>()
                        .map(SourceData::types)
                        .unwrap_or_default();
                    (OfferData::Client(source.clone()), types)
                }
                Selection::Host(paste) => (
                    OfferData::Host(Arc::clone(paste)),
                    paste.mimes().map(str::to_owned).collect(),
                ),
            };
            let Ok(offer) = client.create_resource::<WlDataOffer, OfferData, State>(
                &self.handle,
                device.version(),
                data,
            ) else {
                continue;
            };
            device.data_offer(&offer);
            for kind in types {
                offer.offer(kind);
            }
            device.selection(Some(&offer));
        }
    }
}
