//! `wl_seat` with one pointer and one keyboard, both driven by this computer.

use std::collections::{BTreeSet, VecDeque};
use std::os::fd::{AsFd, OwnedFd};

use cm_desktop_wire::CursorShape;
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_server::protocol::wl_pointer::{self, WlPointer};
use wayland_server::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::keys::{KEYMAP, Keys};
use crate::linux::state::State;
use crate::linux::surface::Role;
use crate::linux::window::WindowKey;
use crate::roles::{RoleKind, may_take};

/// Key repeat as a Mac sets it by default: about 30 a second after half a second.
const REPEAT_RATE: i32 = 30;
const REPEAT_DELAY: i32 = 500;
/// Serials of recent presses a client may start a move, resize or grab with.
const RECENT_SERIALS: usize = 16;

pub(crate) struct Seat {
    pub pointers: Vec<WlPointer>,
    pub keyboards: Vec<WlKeyboard>,
    pub pointer_focus: Option<(WlSurface, WindowKey)>,
    pub buttons: BTreeSet<u32>,
    recent_presses: VecDeque<u32>,
    recent_keys: VecDeque<u32>,
    /// The window this computer says has keyboard focus.
    pub keyboard_window: Option<WindowKey>,
    /// The surface that gets keys: that window, or the top popup grabbing in it.
    pub keyboard_focus: Option<WlSurface>,
    pub keys: Keys,
    /// Popups holding a grab, bottom first.
    pub grabs: Vec<WindowKey>,
    pub cursor: Option<CursorShape>,
    keymap: OwnedFd,
    keymap_size: u32,
}

impl Seat {
    /// The keymap goes to clients in a sealed memfd they can map but not change.
    pub fn new() -> std::io::Result<Self> {
        use rustix::fs::{MemfdFlags, SealFlags};
        let fd = rustix::fs::memfd_create(
            "cm-desktop-keymap",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?;
        let mut bytes = KEYMAP.as_bytes().to_vec();
        bytes.push(0);
        let mut written = 0;
        while written < bytes.len() {
            written += rustix::io::write(&fd, &bytes[written..])?;
        }
        rustix::fs::fcntl_add_seals(
            &fd,
            SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
        )?;
        Ok(Self {
            pointers: Vec::new(),
            keyboards: Vec::new(),
            pointer_focus: None,
            buttons: BTreeSet::new(),
            recent_presses: VecDeque::new(),
            recent_keys: VecDeque::new(),
            keyboard_window: None,
            keyboard_focus: None,
            keys: Keys::default(),
            grabs: Vec::new(),
            cursor: None,
            keymap: fd,
            keymap_size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        })
    }

    pub fn note_press(&mut self, serial: u32) {
        push_recent(&mut self.recent_presses, serial);
    }

    pub fn note_key(&mut self, serial: u32) {
        push_recent(&mut self.recent_keys, serial);
    }

    pub fn is_recent_press(&self, serial: u32) -> bool {
        self.recent_presses.contains(&serial)
    }

    pub fn is_recent_input(&self, serial: u32) -> bool {
        self.recent_presses.contains(&serial) || self.recent_keys.contains(&serial)
    }

    /// The window's frame on this computer takes over the pointer (a move or resize): the
    /// release never reaches the client.
    pub fn end_implicit_grab(&mut self) {
        self.buttons.clear();
    }

    pub fn pointers_of(&self, client: &ObjectId) -> impl Iterator<Item = &WlPointer> + '_ {
        let client = client.clone();
        self.pointers
            .iter()
            .filter(move |pointer| pointer.id().same_client_as(&client))
    }

    pub fn keyboards_of(&self, client: &ObjectId) -> impl Iterator<Item = &WlKeyboard> + '_ {
        let client = client.clone();
        self.keyboards
            .iter()
            .filter(move |keyboard| keyboard.id().same_client_as(&client))
    }

    pub fn forget_surface(&mut self, id: &ObjectId) {
        if self
            .pointer_focus
            .as_ref()
            .is_some_and(|(surface, _)| surface.id() == *id)
        {
            self.pointer_focus = None;
        }
        if self
            .keyboard_focus
            .as_ref()
            .is_some_and(|surface| surface.id() == *id)
        {
            self.keyboard_focus = None;
        }
    }

    pub fn forget_window(&mut self, key: WindowKey) {
        if self.keyboard_window == Some(key) {
            self.keyboard_window = None;
        }
        if self
            .pointer_focus
            .as_ref()
            .is_some_and(|(_, window)| *window == key)
        {
            self.pointer_focus = None;
        }
        self.grabs.retain(|grab| *grab != key);
    }

    fn send_keymap(&self, keyboard: &WlKeyboard) {
        keyboard.keymap(KeymapFormat::XkbV1, self.keymap.as_fd(), self.keymap_size);
        if keyboard.version() >= 4 {
            keyboard.repeat_info(REPEAT_RATE, REPEAT_DELAY);
        }
    }
}

fn push_recent(recent: &mut VecDeque<u32>, serial: u32) {
    if recent.len() >= RECENT_SERIALS {
        recent.pop_front();
    }
    recent.push_back(serial);
}

impl GlobalDispatch<WlSeat, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlSeat>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let seat = data_init.init(resource, ());
        seat.capabilities(Capability::Pointer | Capability::Keyboard);
        if seat.version() >= 2 {
            seat.name("seat0".into());
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlSeat,
        request: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_seat::Request::GetPointer { id } => {
                let pointer = data_init.init(id, ());
                state.seat.pointers.push(pointer);
            }
            wl_seat::Request::GetKeyboard { id } => {
                let keyboard = data_init.init(id, ());
                state.seat.send_keymap(&keyboard);
                let focus = state.seat.keyboard_focus.clone();
                if let Some(surface) = focus
                    && keyboard.id().same_client_as(&surface.id())
                {
                    let serial = state.next_serial();
                    state.enter_keyboard(&keyboard, &surface, serial);
                }
                state.seat.keyboards.push(keyboard);
            }
            wl_seat::Request::GetTouch { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        pointer: &WlPointer,
        request: wl_pointer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let wl_pointer::Request::SetCursor { surface, .. } = request {
            if !state.has_pointer_focus(&pointer.id()) {
                return;
            }
            let shape = match surface {
                None => CursorShape::None,
                Some(surface) => {
                    if let Some(entry) = state.surfaces.get_mut(&surface.id())
                        && may_take(entry.role_kind(), RoleKind::Cursor)
                    {
                        entry.role = Role::Cursor;
                    }
                    CursorShape::Default
                }
            };
            state.set_cursor(shape);
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, pointer: &WlPointer, _: &()) {
        state
            .seat
            .pointers
            .retain(|other| other.id() != pointer.id());
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlKeyboard,
        _: wl_keyboard::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _: ClientId, keyboard: &WlKeyboard, _: &()) {
        state
            .seat
            .keyboards
            .retain(|other| other.id() != keyboard.id());
    }
}

impl State {
    /// Whether a resource's client owns the surface under the pointer.
    pub fn has_pointer_focus(&self, resource: &ObjectId) -> bool {
        self.seat
            .pointer_focus
            .as_ref()
            .is_some_and(|(surface, _)| surface.id().same_client_as(resource))
    }

    pub fn set_cursor(&mut self, shape: CursorShape) {
        if self.seat.cursor == Some(shape) {
            return;
        }
        self.seat.cursor = Some(shape);
        self.send(&cm_desktop_wire::ToHost::Cursor { shape });
    }

    fn enter_keyboard(&self, keyboard: &WlKeyboard, surface: &WlSurface, serial: u32) {
        let keys: Vec<u8> = self
            .seat
            .keys
            .pressed()
            .flat_map(|code| code.to_ne_bytes())
            .collect();
        keyboard.enter(serial, surface, keys);
        let modifiers = self.seat.keys.modifiers();
        keyboard.modifiers(
            serial,
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group,
        );
    }

    /// Moves keyboard focus to the window this computer focused, or the top popup grabbing
    /// in it, telling the clients involved.
    pub fn refresh_keyboard_focus(&mut self) {
        let window = self.seat.keyboard_window;
        let grab = self.seat.grabs.last().copied().filter(|grab| {
            window.is_some_and(|window| self.windows.root(*grab) == self.windows.root(window))
        });
        let target = grab
            .or(window)
            .and_then(|key| self.windows.get(key))
            .filter(|window| window.wire.is_some())
            .and_then(|window| self.surfaces.get(&window.surface))
            .map(|surface| surface.resource.clone());
        let current = self.seat.keyboard_focus.clone();
        if current.as_ref().map(Resource::id) == target.as_ref().map(Resource::id) {
            return;
        }
        if let Some(old) = &current {
            let serial = self.next_serial();
            for keyboard in self.seat.keyboards_of(&old.id()) {
                keyboard.leave(serial, old);
            }
            self.text_input_leave(old);
        }
        self.seat.keyboard_focus = target.clone();
        if let Some(new) = &target {
            let serial = self.next_serial();
            for keyboard in self.seat.keyboards_of(&new.id()) {
                self.enter_keyboard(keyboard, new, serial);
            }
            self.text_input_enter(new);
            self.offer_selection(&new.id());
        }
    }
}
