//! Self-tests: the interface runs them in its window, which never appears, and then quits, so
//! measurements need no one at the keyboard.
//!
//! - `CM_SELF_TEST=terminal`: terminal output and Ctrl+C (see `docs/desktop.md`).
//!
//! Only programs outside an app bundle (a build folder) honor `CM_SELF_TEST`, release builds
//! included; the installed app ignores it (`cm_client::env_override`).

use cm_client::{EnvOverride, env_override};
use tauri::Runtime;
use tauri::plugin::{Builder, TauriPlugin};

/// The self-tests the interface knows; any other name is ignored.
const KNOWN: &[&str] = &["terminal"];

/// A self-test this run was asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SelfTest {
    name: &'static str,
}

/// The self-test this run was asked for, if any.
pub(crate) fn requested() -> Option<SelfTest> {
    let value = env_override(EnvOverride::SelfTest)?;
    parse(value.to_str()?)
}

fn parse(value: &str) -> Option<SelfTest> {
    let first = value.split_whitespace().next()?;
    let name = KNOWN.iter().copied().find(|known| *known == first)?;
    Some(SelfTest { name })
}

/// Tells the page which self-test to run, before any of its own scripts.
pub(crate) fn announce<R: Runtime>(test: &SelfTest) -> TauriPlugin<R> {
    // `name` is one of `KNOWN`, so nothing needs escaping.
    let SelfTest { name } = test;
    Builder::new("self-test")
        .js_init_script(format!("window.__CM_SELF_TEST__ = '{name}';"))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_its_self_tests_and_nothing_else() {
        assert_eq!(parse("terminal").unwrap().name, "terminal");
        assert_eq!(parse("  terminal ").unwrap().name, "terminal");
        assert_eq!(parse("browser"), None);
        assert_eq!(parse("terminals"), None);
        assert_eq!(parse(""), None);
    }
}
