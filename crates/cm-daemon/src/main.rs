//! `cm-daemon run [--foreground]`: the background service. Clients start it on demand.
//! `cm-daemon presence-check …` shows the system's verification dialog once and changes
//! nothing, for trying it on a real computer.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(("presence-check", rest)) = args
        .split_first()
        .map(|(first, rest)| (first.as_str(), rest))
    {
        return cm_daemon::presence_check(rest);
    }
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["run"] => cm_daemon::run(false),
        ["run", "--foreground"] => cm_daemon::run(true),
        _ => {
            eprintln!("usage: cm-daemon run [--foreground] | cm-daemon presence-check [options]");
            ExitCode::from(2)
        }
    }
}
