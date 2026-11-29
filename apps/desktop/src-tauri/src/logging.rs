//! `gui.log` beside the daemon's logs: the shell's own messages, cm-client's (through
//! tracing's `log` bridge), and errors the interface reports. Level from `CM_LOG`, like the
//! daemon, defaulting to `info`.

use std::path::PathBuf;

use cm_client::{EnvOverride, env_override};
use tauri::Runtime;
use tauri::plugin::TauriPlugin;
use tauri_plugin_log::log::LevelFilter;
use tauri_plugin_log::{RotationStrategy, Target, TargetKind};

/// Claude Manager's own log; each desktop helper writes `desktop-<account>` beside it.
pub(crate) const MAIN_FILE: &str = "gui";
const MAX_FILE_BYTES: u128 = 4 * 1024 * 1024;
const KEPT_FILES: usize = 3;

pub(crate) fn plugin<R: Runtime>(log_dir: Option<PathBuf>, file_name: &str) -> TauriPlugin<R> {
    let file = match log_dir {
        Some(path) => TargetKind::Folder {
            path,
            file_name: Some(file_name.to_owned()),
        },
        None => TargetKind::LogDir {
            file_name: Some(file_name.to_owned()),
        },
    };
    let mut targets = vec![Target::new(file)];
    if cfg!(debug_assertions) {
        targets.push(Target::new(TargetKind::Stderr));
    }
    tauri_plugin_log::Builder::new()
        .clear_targets()
        .targets(targets)
        .level(level(
            env_override(EnvOverride::Log)
                .as_deref()
                .and_then(|value| value.to_str()),
        ))
        // The windowing libraries are chatty at info level.
        .level_for("tao", LevelFilter::Warn)
        .level_for("wry", LevelFilter::Warn)
        .rotation_strategy(RotationStrategy::KeepSome(KEPT_FILES))
        .max_file_size(MAX_FILE_BYTES)
        .format(|out, message, record| {
            out.finish(format_args!(
                "{} {:>5} {}: {}",
                jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S%.6fZ"),
                record.level(),
                record.target(),
                message
            ));
        })
        .build()
}

/// Accepts a plain level name; the daemon's richer filter syntax falls back to `info`.
fn level(setting: Option<&str>) -> LevelFilter {
    match setting
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("off") => LevelFilter::Off,
        Some("error") => LevelFilter::Error,
        Some("warn") => LevelFilter::Warn,
        Some("debug") => LevelFilter::Debug,
        Some("trace") => LevelFilter::Trace,
        _ => LevelFilter::Info,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_levels_and_defaults_to_info() {
        assert_eq!(level(Some("debug")), LevelFilter::Debug);
        assert_eq!(level(Some(" WARN ")), LevelFilter::Warn);
        assert_eq!(level(Some("cm_desktop=trace")), LevelFilter::Info);
        assert_eq!(level(None), LevelFilter::Info);
    }
}
