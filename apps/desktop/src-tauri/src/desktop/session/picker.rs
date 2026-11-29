//! The session's side of the folder picker: it shows the picker in a page, relays Linux's
//! folder listings to the page that asked, and hands the person's answer to the engine.

use std::collections::BTreeMap;

use cm_desktop_wire::WindowId;
use cm_model::InstanceId;
use cm_proto::ApiError;
use tauri::Manager;
use tokio::sync::oneshot;

use super::Session;
use crate::desktop::engine::{Chooser, Listing, PageMessage};
use crate::streams::send_json;

/// Linux listings waited for at once; an older one is given up for a newer.
const MAX_LISTINGS: usize = 8;

/// What a picker's commands need to know about it.
pub(in crate::desktop) struct PickerContext {
    pub(in crate::desktop) instance: InstanceId,
    pub(in crate::desktop) chooser: Chooser,
}

pub(in crate::desktop) type ListingReply = oneshot::Sender<Result<Listing, ApiError>>;

#[derive(Default)]
pub(super) struct Listings {
    next: u32,
    waiting: BTreeMap<u32, ListingReply>,
}

impl Session {
    /// Shows the picker in `toplevel`'s page, in this computer's language.
    pub(super) fn show_picker(&self, toplevel: WindowId, chooser: Chooser) {
        let Some(channel) = self.channels.get(&toplevel) else {
            return;
        };
        let language = self
            .app
            .try_state::<crate::native::NativeState>()
            .map(|state| state.language());
        #[cfg(target_os = "macos")]
        let language = language.or_else(|| {
            self.app
                .try_state::<super::super::PageLanguage>()
                .map(|page| page.0)
        });
        let language = language.unwrap_or(cm_model::Language::En);
        let message = PageMessage::Picker {
            request: chooser.request,
            title: chooser.title,
            accept_label: chooser.accept_label,
            multiple: chooser.multiple,
            language: language.as_str(),
            platform: super::super::commands::PLATFORM,
        };
        send_json(channel, &message);
    }

    pub(super) fn picker_context(&self, toplevel: WindowId, request: u32) -> Option<PickerContext> {
        self.engine
            .chooser_of(toplevel, request)
            .map(|chooser| PickerContext {
                instance: self.instance,
                chooser: chooser.clone(),
            })
    }

    pub(super) fn list_linux_folders(
        &mut self,
        toplevel: WindowId,
        request: u32,
        path: String,
        reply: ListingReply,
    ) {
        if self.engine.chooser_of(toplevel, request).is_none() {
            let _ = reply.send(Err(ApiError::not_found("folder picker", request)));
            return;
        }
        let listings = &mut self.listings;
        listings.next = listings.next.wrapping_add(1);
        let listing = listings.next;
        if !self.engine.list_folders(listing, path) {
            let _ = reply.send(Err(ApiError::not_found("folder picker", request)));
            return;
        }
        while self.listings.waiting.len() >= MAX_LISTINGS {
            self.listings.waiting.pop_first();
        }
        self.listings.waiting.insert(listing, reply);
    }

    pub(super) fn folders_listed(&mut self, listing: u32, folders: Listing) {
        if let Some(reply) = self.listings.waiting.remove(&listing) {
            let _ = reply.send(Ok(folders));
        }
    }

    /// The picker closed: nobody waits for its listings any more.
    pub(super) fn picker_closed(&mut self) {
        self.listings.waiting.clear();
    }
}
