//! How results and errors look in the terminal. Colors follow NO_COLOR and whether the
//! stream is a terminal.

use std::path::{Path, PathBuf};

use anstyle::{AnsiColor, Style};
use cm_proto::catalog::{ErrorText, describe};
use cm_proto::{ApiError, ErrorCode};
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use crate::app::Failure;
use crate::i18n::Texts;

pub(crate) const BOLD: Style = Style::new().bold();
pub(crate) const DIM: Style = Style::new().dimmed();
pub(crate) const WARN: Style = AnsiColor::Yellow.on_default();
pub(crate) const BAD: Style = AnsiColor::Red.on_default().bold();
pub(crate) const GOOD: Style = AnsiColor::Green.on_default();

/// Prints an error from the daemon as "what happened" plus "how to fix it".
pub(crate) fn print_error(texts: Texts, error: &ApiError) {
    let text = error_text(texts, error);
    let label = texts.get("error.label");
    anstream::eprintln!("{BAD}{label}{BAD:#}{}", text.title);
    if !text.hint.is_empty() {
        anstream::eprintln!("{}", text.hint);
    }
    tracing_detail(error);
}

/// The catalog's text. For a proxy it is about a link just given, cut short most of the time;
/// a saved proxy is named instead, and so is the setting a proxy is refused for.
fn error_text(texts: Texts, error: &ApiError) -> ErrorText {
    let mut text = describe(error, texts.language());
    if error.code != ErrorCode::ProxyLinkInvalid {
        return text;
    }
    if let Some(proxy) = error.param("proxy") {
        text.title = texts.format("proxy.saved_unusable", &[("proxy", &proxy)]);
    }
    text.hint = match (error.param("reason"), error.param("setting")) {
        (Some("forbidden_setting"), Some(setting)) => {
            texts.format("proxy.setting_forbidden", &[("setting", &setting)])
        }
        (Some("environment_value"), Some(setting)) => {
            texts.format("proxy.setting_environment", &[("setting", &setting)])
        }
        (Some("forbidden_mask"), Some(mask)) => {
            texts.format("proxy.mask_forbidden", &[("mask", &mask)])
        }
        (Some("repeated_setting"), _) => texts.get("proxy.setting_repeated").to_owned(),
        _ => return text,
    };
    text
}

/// Prints a message that the command line tool wrote itself.
pub(crate) fn print_problem(texts: Texts, message: &str) {
    let label = texts.get("error.label");
    anstream::eprintln!("{BAD}{label}{BAD:#}{message}");
}

pub(crate) fn print_hint(message: &str) {
    anstream::eprintln!("{DIM}{message}{DIM:#}");
}

/// Prints what the daemon answered as it is, for scripts: the same whatever the language.
pub(crate) fn print_json(value: &impl Serialize) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
    println!("{text}");
    Ok(())
}

/// The English message and code, for bug reports; shown only with CM_DEBUG set.
fn tracing_detail(error: &ApiError) {
    if is_debugging() {
        anstream::eprintln!("{DIM}[{}] {}{DIM:#}", error.code, error.message);
    }
}

/// Whether `CM_DEBUG` asks for details meant for bug reports.
pub(crate) fn is_debugging() -> bool {
    cm_client::env_override(cm_client::EnvOverride::Debug).is_some()
}

/// A home-relative spelling for messages, such as `~/Developer/app`.
pub(crate) fn home_relative(path: &str) -> String {
    let home = cm_client::user_home_dir().unwrap_or_else(|_| PathBuf::from("/nonexistent"));
    let shown = shown_path(path);
    match Path::new(&shown).strip_prefix(&home) {
        Ok(relative) if relative.as_os_str().is_empty() => "~".to_owned(),
        Ok(relative) => format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display()),
        Err(_) => shown,
    }
}

/// A stored path as people write it, without the prefix of a canonical Windows path.
pub(crate) fn shown_path(path: &str) -> String {
    cm_platform::without_verbatim_prefix(Path::new(path))
        .display()
        .to_string()
}

/// `text` quoted for a shell command line, when it needs quoting.
pub(crate) fn quoted(text: &str) -> String {
    shlex::try_quote(text).map_or_else(|_| text.to_owned(), |quoted| quoted.into_owned())
}

/// A table whose columns line up, counting wide (CJK) characters as two columns.
pub(crate) struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub(crate) fn new(headers: Vec<String>) -> Self {
        Self {
            headers,
            rows: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, row: Vec<String>) {
        self.rows.push(row);
    }

    pub(crate) fn render(&self) -> String {
        let mut widths: Vec<usize> = self.headers.iter().map(|header| header.width()).collect();
        for row in &self.rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.width());
            }
        }
        let mut output = String::new();
        let header = line(&self.headers, &widths);
        output.push_str(&format!("{BOLD}{header}{BOLD:#}\n"));
        for row in &self.rows {
            output.push_str(&line(row, &widths));
            output.push('\n');
        }
        output
    }
}

fn line(cells: &[String], widths: &[usize]) -> String {
    let last = cells.len().saturating_sub(1);
    let mut text = String::new();
    for (index, (cell, width)) in cells.iter().zip(widths).enumerate() {
        text.push_str(cell);
        if index < last {
            text.push_str(&" ".repeat(width.saturating_sub(cell.width()) + 2));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    #[test]
    fn a_proxy_refused_for_a_setting_says_which() {
        let refused = ApiError::new(ErrorCode::ProxyLinkInvalid, "refused");
        for &language in Language::ALL {
            let text = |error: &ApiError| error_text(Texts::new(language), error);
            let general = text(&refused);
            assert_eq!(general, describe(&refused, language));

            let forbidden = refused.clone().with_param("reason", "forbidden_setting");
            assert_eq!(text(&forbidden), general, "no setting to name");
            let named = text(&forbidden.with_param("setting", "domainStrategy"));
            assert_eq!(named.title, general.title);
            assert!(named.hint.contains("domainStrategy"), "{language}");
            for (reason, setting, words) in [
                ("environment_value", "address", &["address", "env:"][..]),
                ("forbidden_mask", "realm", &["realm", "finalmask", "fm"]),
            ] {
                let refused = refused.clone().with_param("reason", reason);
                assert_eq!(text(&refused), general, "nothing to name");
                let hint = text(&refused.with_param("setting", setting)).hint;
                assert!(
                    words.iter().all(|word| hint.contains(word)),
                    "{language}: {hint}"
                );
            }
            let repeated = refused.clone().with_param("reason", "repeated_setting");
            assert!(text(&repeated).hint.contains("Address"), "{language}");

            let saved = text(&refused.clone().with_param("proxy", "Tokyo"));
            assert!(saved.title.contains("Tokyo"), "{language}");
            assert_eq!(saved.hint, general.hint);
        }
    }

    #[test]
    fn aligns_wide_characters() {
        let mut table = Table::new(vec!["帳號".into(), "STATUS".into()]);
        table.push(vec!["Work".into(), "執行中".into()]);
        table.push(vec!["工作用".into(), "ok".into()]);
        let rendered = anstream::adapter::strip_str(&table.render()).to_string();
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines[0], "帳號    STATUS");
        assert_eq!(lines[1], "Work    執行中");
        assert_eq!(lines[2], "工作用  ok");
    }
}
