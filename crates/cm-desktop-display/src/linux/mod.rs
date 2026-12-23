//! The display server proper; Linux only.

mod activation;
mod app;
mod chrome;
mod clients;
mod clipboard;
mod commit;
mod compositor;
mod copy_out;
mod cursor_shape;
mod decoration;
mod dnd;
mod file_manager;
mod folders;
mod fractional_scale;
mod frame_out;
mod from_host;
mod host;
mod inherited;
mod input;
mod keyring;
mod lingering;
mod main_window;
mod mapping;
mod open_url;
mod output;
mod paste;
mod popup;
mod portal;
mod reaper;
mod repaint;
mod seat;
mod session;
mod shell;
mod shm;
mod sound;
mod state;
mod stream;
mod subsurface;
mod surface;
mod text_input;
mod toplevel;
mod viewporter;
mod window;
mod windowing;
mod windowless;

use std::process::ExitCode;

use crate::args::Command;

pub(crate) fn run(command: Command) -> ExitCode {
    match command {
        Command::Session {
            dir,
            app: kind,
            buttons,
            stdin_fd,
            stdout_fd,
            stderr_fd,
            plugin_dir,
            shell_prefix,
        } => {
            // Stderr first, so trouble with the others is reported where it is read.
            for (fd, stdio) in [
                (stderr_fd, inherited::Stdio::Err),
                (stdin_fd, inherited::Stdio::In),
                (stdout_fd, inherited::Stdio::Out),
            ] {
                if let Some(fd) = fd {
                    inherited::restore(fd, stdio);
                }
            }
            let code_tab = app::code_tab_env(plugin_dir.as_deref(), shell_prefix.as_deref());
            session::run(&dir, kind, buttons, code_tab)
        }
        Command::OpenUrl { url } => open_url::run(&url),
    }
}
