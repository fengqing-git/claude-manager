//! `zwp_text_input_v3`: where the caret of a text field is, and composed text from the input
//! method on this computer.

use cm_desktop_wire::ToHost;
use wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::{
    self, ZwpTextInputManagerV3,
};
use wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{self, ZwpTextInputV3};
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::geometry::Rect;
use crate::linux::state::State;

#[derive(Default, Clone, Copy)]
struct Fields {
    is_enabled: bool,
    /// Surface-local; `None` until the client says where its caret is.
    rect: Option<Rect>,
}

struct TextInput {
    resource: ZwpTextInputV3,
    pending: Fields,
    current: Fields,
    commits: u32,
    /// The focused surface this object was told it entered.
    entered: Option<ObjectId>,
}

#[derive(Default)]
pub(crate) struct TextInputs {
    all: Vec<TextInput>,
    /// What this computer was last told: the window and whether a field is active.
    sent: Option<(u32, bool, Rect)>,
}

impl TextInputs {
    pub fn forget_surface(&mut self, id: &ObjectId) {
        for input in &mut self.all {
            if input.entered.as_ref() == Some(id) {
                input.entered = None;
            }
        }
    }
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpTextInputManagerV3>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = request {
            let resource = data_init.init(id, ());
            let mut input = TextInput {
                resource,
                pending: Fields::default(),
                current: Fields::default(),
                commits: 0,
                entered: None,
            };
            if let Some(focus) = &state.seat.keyboard_focus
                && input.resource.id().same_client_as(&focus.id())
            {
                input.resource.enter(focus);
                input.entered = Some(focus.id());
            }
            state.text_inputs.all.push(input);
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Some(input) = state
            .text_inputs
            .all
            .iter_mut()
            .find(|input| input.resource.id() == resource.id())
        else {
            return;
        };
        match request {
            zwp_text_input_v3::Request::Enable => {
                input.pending = Fields {
                    is_enabled: true,
                    rect: None,
                };
            }
            zwp_text_input_v3::Request::Disable => input.pending.is_enabled = false,
            zwp_text_input_v3::Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => input.pending.rect = Some(Rect::new(x, y, width.max(0), height.max(0))),
            zwp_text_input_v3::Request::Commit => {
                input.commits = input.commits.wrapping_add(1);
                input.current = input.pending;
                state.report_text_input();
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, resource: &ZwpTextInputV3, _: &()) {
        state
            .text_inputs
            .all
            .retain(|input| input.resource.id() != resource.id());
        state.report_text_input();
    }
}

impl State {
    pub fn text_input_enter(&mut self, surface: &WlSurface) {
        for input in &mut self.text_inputs.all {
            if input.resource.id().same_client_as(&surface.id()) {
                input.resource.enter(surface);
                input.entered = Some(surface.id());
            }
        }
        self.report_text_input();
    }

    pub fn text_input_leave(&mut self, surface: &WlSurface) {
        for input in &mut self.text_inputs.all {
            if input.entered.as_ref() == Some(&surface.id()) {
                input.resource.leave(surface);
                input.entered = None;
                input.current.is_enabled = false;
            }
        }
        self.report_text_input();
    }

    /// Composed text in progress; empty ends the composition.
    pub fn preedit(&mut self, text: &str, cursor_begin: i32, cursor_end: i32) {
        let length = i32::try_from(text.len()).unwrap_or(i32::MAX);
        let valid =
            |offset: i32| (0..=length).contains(&offset) && text.is_char_boundary(offset as usize);
        let (begin, end) = if valid(cursor_begin) && valid(cursor_end) {
            (cursor_begin, cursor_end)
        } else {
            (length, length)
        };
        if let Some(input) = self.active_text_input() {
            let text = (!text.is_empty()).then(|| text.to_owned());
            input.resource.preedit_string(text, begin, end);
            input.resource.done(input.commits);
        }
    }

    pub fn commit_text(&mut self, text: &str) {
        if let Some(input) = self.active_text_input() {
            input.resource.commit_string(Some(text.to_owned()));
            input.resource.done(input.commits);
        }
    }

    fn active_text_input(&self) -> Option<&TextInput> {
        let focus = self.seat.keyboard_focus.as_ref()?.id();
        self.text_inputs
            .all
            .iter()
            .find(|input| input.entered.as_ref() == Some(&focus) && input.current.is_enabled)
    }

    /// Tells this computer where the active field's caret is, when that changed.
    fn report_text_input(&mut self) {
        let focus = self.seat.keyboard_focus.as_ref().map(Resource::id);
        let window = focus
            .as_ref()
            .and_then(|focus| self.window_of_surface(focus));
        let id = window.and_then(|key| self.windows.get(key)?.wire);
        let (Some(key), Some(id)) = (window, id) else {
            if let Some((id, true, _)) = self.text_inputs.sent {
                self.text_inputs.sent = Some((id, false, Rect::default()));
                self.send(&ToHost::TextInput {
                    id,
                    active: false,
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                });
            }
            return;
        };
        let geometry = self.geometry(key).unwrap_or_default();
        let active = self.active_text_input().map(|input| input.current.rect);
        let rect = active.flatten().map_or_else(Rect::default, |rect| {
            rect.translate(-geometry.x, -geometry.y)
        });
        let report = (id, active.is_some(), rect);
        if self.text_inputs.sent == Some(report) {
            return;
        }
        if !report.1 && self.text_inputs.sent.is_none_or(|sent| !sent.1) {
            self.text_inputs.sent = Some(report);
            return;
        }
        self.text_inputs.sent = Some(report);
        self.send(&ToHost::TextInput {
            id,
            active: report.1,
            x: rect.x,
            y: rect.y,
            width: rect.width as u32,
            height: rect.height as u32,
        });
    }
}
