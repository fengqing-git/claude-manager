//! Claude Desktop's folder chooser, shown as this computer's picker inside one of the
//! session's windows. One at a time, a few a minute: Linux cannot flood the person with
//! pickers. It shows in the window the person uses (or last used) without taking the focus;
//! from elsewhere the window only asks for attention. Choosing is always the person's own
//! click in the picker, and sharing a folder needs its own explicit button there.

use std::time::Duration;

use cm_desktop_wire::{ToGuest, WindowId};
use cm_proto::ApiError;
use tokio::time::Instant;

use super::effects::{Chooser, Listing};
use super::{Effect, Engine, Native, PageMessage};
use crate::desktop::bucket::Bucket;

/// Pickers in a row, and one more after each interval.
const PICKER_BURST: u32 = 3;
const PICKER_REFILL: Duration = Duration::from_secs(10);

/// The open picker: what Linux asked and where it shows.
#[derive(Debug)]
pub(super) struct OpenChooser {
    chooser: Chooser,
    toplevel: Option<WindowId>,
}

pub(super) fn pickers() -> Bucket {
    Bucket::new(PICKER_BURST, PICKER_REFILL)
}

impl Engine {
    /// Linux wants folders.
    pub(super) fn choose_folders(&mut self, chooser: Chooser, now: Instant) {
        let request = chooser.request;
        if self.chooser.is_some() {
            tracing::debug!("refused a folder chooser while another is open");
            self.answer_chooser(request, Vec::new());
            return;
        }
        if !self.pickers.take(now) {
            tracing::info!("refused a folder chooser over the budget");
            self.answer_chooser(request, Vec::new());
            return;
        }
        self.chooser = Some(OpenChooser {
            chooser,
            toplevel: None,
        });
        self.show_chooser();
    }

    /// Linux withdrew its request (Claude Desktop closed the dialog itself).
    pub(super) fn choose_closed(&mut self, request: u32) {
        if self.chooser_request() == Some(request)
            && let Some(open) = self.chooser.take()
            && let Some(toplevel) = open.toplevel
        {
            self.page(toplevel, PageMessage::PickerClosed { request });
        }
    }

    pub(super) fn folders(&mut self, listing: u32, folders: Listing) {
        self.effects.push(Effect::Folders(listing, folders));
    }

    /// The open picker of `toplevel`'s page, if `request` is it.
    pub(in crate::desktop) fn chooser_of(
        &self,
        toplevel: WindowId,
        request: u32,
    ) -> Option<&Chooser> {
        self.chooser
            .as_ref()
            .filter(|open| open.toplevel == Some(toplevel) && open.chooser.request == request)
            .map(|open| &open.chooser)
    }

    /// The person answered in the picker: Linux paths, none when they cancelled.
    pub(in crate::desktop) fn chosen(
        &mut self,
        toplevel: WindowId,
        request: u32,
        folders: Vec<String>,
    ) -> Result<(), ApiError> {
        if self.chooser_of(toplevel, request).is_none() {
            return Err(ApiError::not_found("folder picker", request));
        }
        self.chooser = None;
        self.page(toplevel, PageMessage::PickerClosed { request });
        self.answer_chooser(request, folders);
        Ok(())
    }

    /// Asks Linux for a folder's folders, for the open picker only.
    pub(in crate::desktop) fn list_folders(&mut self, listing: u32, path: String) -> bool {
        if self.chooser.is_none() {
            return false;
        }
        self.guest(ToGuest::ListFolders { listing, path });
        true
    }

    /// Shows the waiting picker in the window the person uses, or used last, or any; it waits
    /// for a window whose page listens.
    pub(super) fn show_chooser(&mut self) {
        let Some(open) = self.chooser.as_ref().filter(|open| open.toplevel.is_none()) else {
            return;
        };
        let chooser = open.chooser.clone();
        let listening = |id: &WindowId| {
            self.toplevels
                .get(id)
                .is_some_and(|state| state.is_attached && !state.is_abandoned)
        };
        let target = self
            .focused
            .filter(listening)
            .or(self.last_focused.filter(listening))
            .or_else(|| self.toplevels.keys().copied().find(listening));
        let Some(toplevel) = target else {
            return;
        };
        if let Some(open) = self.chooser.as_mut() {
            open.toplevel = Some(toplevel);
        }
        if self.focused != Some(toplevel) {
            self.native(toplevel, Native::Attention);
        }
        self.effects.push(Effect::Pick(toplevel, chooser));
    }

    /// The picker's page reloaded: it shows the picker again.
    pub(super) fn chooser_reattached(&mut self, toplevel: WindowId) {
        match self.chooser.as_ref() {
            Some(open) if open.toplevel == Some(toplevel) => {
                let chooser = open.chooser.clone();
                self.effects.push(Effect::Pick(toplevel, chooser));
            }
            Some(open) if open.toplevel.is_none() => self.show_chooser(),
            _ => {}
        }
    }

    /// The picker's window is gone: the person can no longer answer, so it is cancelled.
    pub(super) fn chooser_window_gone(&mut self, toplevel: WindowId) {
        if self
            .chooser
            .as_ref()
            .is_some_and(|open| open.toplevel == Some(toplevel))
            && let Some(open) = self.chooser.take()
        {
            self.answer_chooser(open.chooser.request, Vec::new());
        }
    }

    fn chooser_request(&self) -> Option<u32> {
        self.chooser.as_ref().map(|open| open.chooser.request)
    }

    fn answer_chooser(&mut self, request: u32, folders: Vec<String>) {
        self.guest(ToGuest::Chosen { request, folders });
    }
}
