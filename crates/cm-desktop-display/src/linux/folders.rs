//! The Wayland loop's side of the folder chooser: it holds the open chooser, asks this
//! computer for folders, and lists and checks Linux's folders on threads of their own.
//!
//! Every `list_folders` is answered once while its chooser is open, each on its own thread
//! (at most `MAX_LISTING_WORKERS` at once, the most this computer waits for; one more is
//! answered `failed` straight away), so a newer listing never waits behind an older one.
//! Answers that finish after their chooser closed or was answered are dropped: this computer
//! stopped waiting for them.

use std::time::Instant;

use calloop::LoopHandle;
use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::{ListingError, ToHost};
use futures::channel::oneshot;

use crate::chooser::check::{self, MOUNT_POLL, MOUNT_WAIT};
use crate::chooser::floor::Outcome;
use crate::chooser::home;
use crate::chooser::listing::{self, Listing};
use crate::chooser::options::FolderRequest;
use crate::chooser::requests::Requests;
use crate::linux::portal::{self, Event, Events, MAX_EVENTS, Reply};
use crate::linux::state::State;

#[derive(Default)]
pub(crate) struct Chooser {
    requests: Requests<Reply>,
    /// Where browsing Linux starts; folder choosers are only shown with one.
    home: Option<String>,
    /// For the worker threads; none when the portal is not served.
    events: Option<Events>,
    _connection: Option<zbus::blocking::Connection>,
}

/// Serves the portal before the app starts; without it the app runs on.
pub(crate) fn serve(loop_handle: &LoopHandle<'static, State>, state: &mut State) {
    let (events, queue) = calloop::channel::sync_channel(MAX_EVENTS);
    let inserted = loop_handle.insert_source(queue, |event, _, state: &mut State| {
        if let calloop::channel::Event::Msg(event) = event {
            state.portal_event(event);
        }
    });
    if inserted.is_err() {
        eprintln!("cm-desktop-display: not serving the file chooser portal: no event source");
        return;
    }
    let home = home::user_home(rustix::process::getuid().as_raw());
    if home.is_none() {
        eprintln!("cm-desktop-display: no usable home folder; folder choosers go to GTK");
    }
    state.chooser._connection = portal::start(events.clone(), home.is_some());
    state.chooser.home = home;
    state.chooser.events = Some(events);
}

impl State {
    fn portal_event(&mut self, event: Event) {
        match event {
            Event::Open {
                handle,
                request,
                reply,
            } => self.open_chooser(handle, request, reply),
            Event::Close { handle } => self.close_chooser(&handle),
            Event::Hold { at, wake } => self.hold_answer(at, wake),
            Event::Listed {
                request,
                listing,
                path,
                result,
            } => self.folders_listed(request, listing, path, result),
            Event::Checked { request, folders } => self.folders_checked(request, folders),
        }
    }

    fn open_chooser(&mut self, handle: String, request: FolderRequest, reply: Reply) {
        let Some(home) = self.chooser.home.clone().filter(|_| self.ending.is_none()) else {
            let _ = reply.send(Outcome::Ended);
            return;
        };
        let id = match self.chooser.requests.begin(handle, request.multiple, reply) {
            Ok(id) => id,
            Err(reply) => {
                eprintln!("cm-desktop-display: a folder chooser is open; cancelling another");
                let _ = reply.send(Outcome::Cancelled);
                return;
            }
        };
        let message = ToHost::ChooseFolders {
            request: id,
            title: request.title,
            accept_label: request.accept_label,
            multiple: request.multiple,
            current_folder: request.current_folder,
            home,
        };
        if let Err(error) = message.validate(0) {
            eprintln!("cm-desktop-display: cannot ask for folders: {error}");
            if let Some(open) = self.chooser.requests.end() {
                let _ = open.reply.send(Outcome::Ended);
            }
            return;
        }
        eprintln!("cm-desktop-display: asking this computer for folders (request {id})");
        self.send(&message);
    }

    fn close_chooser(&mut self, handle: &str) {
        if let Some(open) = self.chooser.requests.close(handle) {
            eprintln!(
                "cm-desktop-display: the app withdrew folder request {}",
                open.id
            );
            self.send(&ToHost::ChooseClosed { request: open.id });
            let _ = open.reply.send(Outcome::Closed);
        }
    }

    /// The timer's closure owns `wake`; if it cannot be armed, dropping it answers at once.
    fn hold_answer(&mut self, at: Instant, wake: oneshot::Sender<()>) {
        let mut wake = Some(wake);
        let _ = self
            .loop_handle
            .insert_source(Timer::from_deadline(at), move |_, _, _| {
                if let Some(wake) = wake.take() {
                    let _ = wake.send(());
                }
                TimeoutAction::Drop
            });
    }

    /// This computer's answer to `request`: the folders are checked off the loop, since a
    /// folder shared for this answer may take a moment to appear.
    pub fn folders_chosen(&mut self, request: u32, mut folders: Vec<String>) {
        let Some(is_multiple) = self.chooser.requests.answer(request) else {
            return;
        };
        if !is_multiple && folders.len() > 1 {
            eprintln!(
                "cm-desktop-display: kept the first of {} folders for a single choice",
                folders.len()
            );
            folders.truncate(1);
        }
        let Some(events) = self.chooser.events.clone().filter(|_| !folders.is_empty()) else {
            self.folders_checked(request, Vec::new());
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("chooser-check".into())
            .spawn(move || {
                let found = check::existing_folders(&folders, MOUNT_WAIT, MOUNT_POLL);
                if found.len() < folders.len() {
                    eprintln!(
                        "cm-desktop-display: {} of {} chosen folders are not folders in Linux",
                        folders.len() - found.len(),
                        folders.len()
                    );
                }
                let _ = events.send(Event::Checked {
                    request,
                    folders: found,
                });
            });
        if spawned.is_err() {
            self.folders_checked(request, Vec::new());
        }
    }

    fn folders_checked(&mut self, request: u32, folders: Vec<String>) {
        let Some(open) = self.chooser.requests.finish(request) else {
            return;
        };
        let outcome = if folders.is_empty() {
            Outcome::Cancelled
        } else {
            Outcome::Chosen(folders)
        };
        eprintln!(
            "cm-desktop-display: folder request {} answered with {} folders",
            open.id,
            match &outcome {
                Outcome::Chosen(folders) => folders.len(),
                _ => 0,
            }
        );
        let _ = open.reply.send(outcome);
    }

    pub fn list_folders(&mut self, listing: u32, path: String) {
        let Some(request) = self.chooser.requests.browsing() else {
            self.send(&refused(listing, path, ListingError::Closed));
            return;
        };
        let Some(events) = self.chooser.events.clone() else {
            self.send(&refused(listing, path, ListingError::Closed));
            return;
        };
        if !self.chooser.requests.start_listing() {
            self.send(&refused(listing, path, ListingError::Failed));
            return;
        }
        let asked = path.clone();
        let spawned = std::thread::Builder::new()
            .name("chooser-list".into())
            .spawn(move || {
                let result = listing::list(&asked);
                let _ = events.send(Event::Listed {
                    request,
                    listing,
                    path: asked,
                    result,
                });
            });
        if spawned.is_err() {
            self.chooser.requests.listing_done();
            self.send(&refused(listing, path, ListingError::Failed));
        }
    }

    fn folders_listed(
        &mut self,
        request: u32,
        listing: u32,
        path: String,
        result: Result<Listing, ListingError>,
    ) {
        self.chooser.requests.listing_done();
        if self.chooser.requests.browsing() != Some(request) {
            return;
        }
        let message = match result {
            Ok(found) => ToHost::Folders {
                listing,
                path: found.path,
                entries: found.entries,
                truncated: found.truncated,
                error: None,
            },
            Err(error) => refused(listing, path, error),
        };
        self.send(&message);
    }

    /// The session is ending: an open chooser is answered as ended.
    pub fn end_choosers(&mut self) {
        if let Some(open) = self.chooser.requests.end() {
            let _ = open.reply.send(Outcome::Ended);
        }
    }
}

fn refused(listing: u32, path: String, error: ListingError) -> ToHost {
    ToHost::Folders {
        listing,
        path,
        entries: Vec::new(),
        truncated: false,
        error: Some(error),
    }
}
