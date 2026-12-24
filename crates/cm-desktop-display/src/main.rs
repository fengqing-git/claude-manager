//! `cm-desktop-display`: a Wayland server without a screen inside the account's Linux. Each
//! toplevel of the app it runs (Claude Desktop or Google Chrome) is a window
//! on this computer: frames go out on stdout, input comes in on stdin (`cm-desktop-wire`).
// The pure modules are only used by the Linux server; elsewhere their tests still run.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

mod answering;
mod app_icon;
mod app_spec;
mod args;
mod canvas;
mod chooser;
mod chrome_pages;
mod close_button;
mod closing;
mod damage;
mod frame;
mod geometry;
mod in_flight;
mod input_queue;
mod instances;
mod keys;
mod latest;
#[cfg(target_os = "linux")]
mod linux;
mod lz4_join;
mod offer;
mod on_panic;
mod pack;
mod positioner;
mod presence;
mod repaint;
mod roles;
mod scale;
mod screen;
#[cfg(unix)]
mod sound;
mod stopping;
mod timing;
mod toplevel_states;
mod transfers;
mod url_gate;
mod viewport;
mod window_size;

use std::process::ExitCode;

fn main() -> ExitCode {
    let command = match args::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("cm-desktop-display: {error}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    run(command)
}

#[cfg(target_os = "linux")]
fn run(command: args::Command) -> ExitCode {
    linux::run(command)
}

#[cfg(not(target_os = "linux"))]
fn run(_: args::Command) -> ExitCode {
    eprintln!("cm-desktop-display only runs in Linux");
    ExitCode::from(2)
}
