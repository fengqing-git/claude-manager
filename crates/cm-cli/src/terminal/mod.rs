//! Terminal handling: raw mode, prompts, and the boot spinner.

#[cfg(any(windows, test))]
mod console_text;
#[cfg(windows)]
mod console_windows;
mod progress;
mod prompt;
mod raw;
pub(crate) mod renderer;
mod scratch;
mod secret_echo;

#[cfg(windows)]
pub(crate) use console_windows::ConsoleInput;
pub(crate) use progress::BootSpinner;
pub(crate) use prompt::{confirm, prompt_line, read_secret, read_secret_lines};
pub(crate) use raw::{RawMode, restore_terminal_on_panic};
pub(crate) use scratch::ScratchLines;
