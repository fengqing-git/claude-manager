//! What this computer asks for, after `hello`.

use std::time::Instant;

use cm_desktop_wire::ToGuest;

use crate::close_button::Pointer;
use crate::input_queue::InputQueue;
use crate::linux::state::State;
use crate::offer::Offer;
use crate::timing;
use crate::toplevel_states::ToplevelStates;

impl State {
    pub fn handle_host(&mut self, message: ToGuest, payload: Vec<u8>) {
        if timing::is_on() {
            log_input(&message);
        }
        if InputQueue::is_input(&message) {
            self.input.push(message, Instant::now());
            self.hand_out_input();
        } else {
            self.obey(message, payload);
        }
    }

    pub(crate) fn obey(&mut self, message: ToGuest, payload: Vec<u8>) {
        match message {
            ToGuest::Hello { .. } => {}
            ToGuest::Sound { wanted, delay_ms } => self.heard.tell(wanted, delay_ms),
            ToGuest::Appearance { dark } => {
                crate::linux::app::set_color_scheme_soon(dark);
                self.appearance_switched();
            }
            ToGuest::Output {
                scale,
                width,
                height,
                scale_120,
                work_area,
            } => {
                let screen = crate::screen::Screen::new(width, height, work_area);
                self.update_output(scale, scale_120, screen);
            }
            ToGuest::Configure {
                id,
                width,
                height,
                activated,
                maximized,
                fullscreen,
            } => {
                if let Some(key) = self.window_from_wire(id) {
                    let size = (
                        i32::try_from(width).unwrap_or(i32::MAX),
                        i32::try_from(height).unwrap_or(i32::MAX),
                    );
                    let states = ToplevelStates {
                        activated,
                        maximized,
                        fullscreen,
                    };
                    self.configure_toplevel(key, size, states);
                }
            }
            ToGuest::CloseRequest { id } => {
                self.closing.close_asked(id, Instant::now());
                if let Some(toplevel) = self
                    .window_from_wire(id)
                    .and_then(|key| self.window(key))
                    .and_then(|window| window.toplevel())
                {
                    toplevel.resource.close();
                }
            }
            ToGuest::FrameDone { id, serial } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.frame_done(key, serial);
                }
            }
            ToGuest::PointerMotion { id, x, y, .. } => {
                self.close_button.moved(Pointer { window: id, x, y });
                if let Some(key) = self.window_from_wire(id) {
                    self.pointer_motion(key, x, y);
                }
            }
            ToGuest::PointerLeave { id } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.pointer_leave(key);
                }
            }
            ToGuest::PointerButton {
                id,
                button,
                pressed,
            } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.note_close_click((id, key), (button, pressed));
                    self.pointer_button(key, button, pressed);
                }
            }
            ToGuest::Scroll {
                id,
                dx,
                dy,
                discrete,
            } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.scroll(key, dx, dy, discrete);
                }
            }
            ToGuest::Key { code, pressed, .. } => self.key(code, pressed),
            ToGuest::KeyboardFocus { id } => {
                let key = id.and_then(|id| self.window_from_wire(id));
                self.keyboard_focus(key);
            }
            ToGuest::Preedit {
                text,
                cursor_begin,
                cursor_end,
                ..
            } => self.preedit(&text, cursor_begin, cursor_end),
            ToGuest::Commit { text, .. } => self.commit_text(&text),
            ToGuest::ClipboardSet { text } => self.set_host_selection(Offer::text(&text)),
            ToGuest::Activate => self.activate_app(),
            ToGuest::OpenUri { url } => self.open_uri(&url),
            ToGuest::OpenPage { url } => self.open_page(url),
            ToGuest::ClipboardOffer { items, files } => {
                self.clipboard_offer(&items, &files, &payload);
            }
            ToGuest::FileBegin {
                transfer,
                name,
                size,
            } => self.file_begin(transfer, &name, size),
            ToGuest::FileChunk { transfer } => self.file_chunk(transfer, &payload),
            ToGuest::FileEnd { transfer } => self.file_end(transfer),
            ToGuest::FileAbort { transfer } => self.transfers.abort(transfer),
            ToGuest::DragEnter { id, x, y } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.drag_enter(key, x, y);
                }
            }
            ToGuest::DragMotion { id, x, y } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.drag_motion(key, x, y);
                }
            }
            ToGuest::DragLeave { id } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.drag_leave(key);
                }
            }
            ToGuest::DragDrop { id, x, y, files } => {
                if let Some(key) = self.window_from_wire(id) {
                    self.drag_drop(key, x, y, &files);
                }
            }
            ToGuest::Chosen { request, folders } => self.folders_chosen(request, folders),
            ToGuest::ListFolders { listing, path } => self.list_folders(listing, path),
        }
    }
}

/// Messages whose effect on the next frame is measured.
fn log_input(message: &ToGuest) {
    let kind = match message {
        ToGuest::Configure { width, height, .. } => {
            timing::line(format_args!("input configure {width}x{height}"));
            return;
        }
        ToGuest::PointerMotion { .. } => "motion",
        ToGuest::PointerButton { .. } => "button",
        ToGuest::Scroll { .. } => "scroll",
        ToGuest::Key { pressed: true, .. } => "key",
        ToGuest::Commit { .. } => "commit",
        _ => return,
    };
    timing::line(format_args!("input {kind}"));
}
