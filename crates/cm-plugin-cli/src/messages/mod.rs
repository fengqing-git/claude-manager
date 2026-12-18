//! What reports say to people, in their language. A finding's code and arguments are the same
//! in every language and in `--json`; only the words are here.

mod en;
mod zh_cn;
mod zh_tw;

use std::fmt::Write as _;

use crate::lang::Lang;
use crate::manifest::{OFFICIAL_SCOPES, SCOPES};
use crate::report::{Finding, Outcome, Report, Severity};

/// The words of the report around the findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ui {
    Error,
    Warning,
    Ignored,
    /// `{plugin}`: the plugin passed `check`.
    Passed,
    /// `{plugin}`, `{file}`.
    Fetched,
    Built,
    Packed,
    Zipped,
    /// `{count}`: problems to fix.
    Problems,
    /// cm-plugin could not finish.
    Stopped,
    /// What the tool that failed wrote last.
    Log,
    /// `{kind}`-specific names of what was made.
    Component,
    Package,
    Source,
    Dependencies,
    /// `{size}`, `{sha256}`.
    Made,
    /// `{hash}`, `{files}`.
    SdkHash,
    /// `{names}`.
    LeftOut,
    /// `{count}`.
    AndMore,
    /// `{tools}`.
    Tools,
}

/// What a finding says, in `lang`.
pub fn finding(finding: &Finding, lang: Lang) -> String {
    let text = match lang {
        Lang::En => en::finding(finding),
        Lang::ZhTw => zh_tw::finding(finding),
        Lang::ZhCn => zh_cn::finding(finding),
    };
    text.or_else(|| en::finding(finding))
        .unwrap_or_else(|| finding.code.replace('_', " "))
}

pub fn ui(key: Ui, lang: Lang) -> &'static str {
    match lang {
        Lang::En => en::ui(key),
        Lang::ZhTw => zh_tw::ui(key),
        Lang::ZhCn => zh_cn::ui(key),
    }
}

/// `template` with each `{name}` replaced.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

/// A size for people: bytes, KiB or MiB.
pub fn size(bytes: &str) -> String {
    let Ok(bytes) = bytes.parse::<u64>() else {
        return bytes.to_owned();
    };
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The capabilities any plugin may ask for, as a list for people.
fn open_scopes() -> String {
    let open: Vec<&str> = SCOPES
        .iter()
        .filter(|scope| !OFFICIAL_SCOPES.contains(scope))
        .copied()
        .collect();
    open.join(", ")
}

/// The arguments of a finding, for the messages of each language.
pub(crate) struct Args<'a>(pub &'a Finding);

impl<'a> Args<'a> {
    /// An argument, empty when there is none.
    pub fn get(&self, name: &str) -> &'a str {
        self.0.get(name).unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.get(name).is_some()
    }

    pub fn file(&self) -> &'a str {
        self.0.file.as_deref().unwrap_or_default()
    }

    pub fn pointer(&self) -> &'a str {
        self.0.path.as_deref().unwrap_or_default()
    }

    /// The field the pointer ends at: `scope` for `/permissions/0/scope`.
    pub fn field(&self) -> &'a str {
        self.pointer().rsplit('/').next().unwrap_or_default()
    }

    /// The pointer without its leading slash, as people read it: `permissions/0/scope`.
    pub fn at(&self) -> &'a str {
        self.pointer().trim_start_matches('/')
    }

    /// Whether all that is wrong is `floating` on a page with a place other than a window.
    pub fn floats_elsewhere(&self) -> bool {
        let page = self.at().strip_prefix("ui/placements/");
        self.get("names") == "floating" && page.is_some_and(|page| !page.contains('/'))
    }

    pub fn size(&self, name: &str) -> String {
        size(self.get(name))
    }

    /// A list argument (`a, b, c`) as code: `` `a`, `b` `` then `last` and `` `c` ``.
    pub fn code_list(&self, name: &str, separator: &str, last: &str) -> String {
        let names: Vec<String> = self
            .get(name)
            .split(", ")
            .filter(|item| !item.is_empty())
            .map(|item| format!("`{item}`"))
            .collect();
        match names.split_last() {
            Some((only, [])) => only.clone(),
            Some((final_name, rest)) => format!("{}{last}{final_name}", rest.join(separator)),
            None => String::new(),
        }
    }
}

fn severity(severity: Severity, lang: Lang) -> &'static str {
    ui(
        match severity {
            Severity::Error => Ui::Error,
            Severity::Warning => Ui::Warning,
            Severity::Ignored => Ui::Ignored,
        },
        lang,
    )
}

fn header(finding: &Finding, lang: Lang) -> String {
    let mut header = format!("{}[{}]", severity(finding.severity, lang), finding.code);
    let mut place = Vec::new();
    if let Some(file) = &finding.file {
        match finding.line {
            Some(line) => place.push(format!("{file}:{line}")),
            None => place.push(file.clone()),
        }
    }
    if let Some(path) = finding.path.as_deref().filter(|path| !path.is_empty()) {
        place.push(path.to_owned());
    }
    if !place.is_empty() {
        header.push_str(": ");
        header.push_str(&place.join(" "));
    }
    header
}

/// The report as people read it.
pub fn human(report: &Report, lang: Lang) -> String {
    let mut out = String::new();
    let mut findings: Vec<&Finding> = report.findings.iter().collect();
    findings.sort_by_key(|finding| match finding.severity {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Ignored => 2,
    });
    for finding in findings {
        let _ = writeln!(out, "{}", header(finding, lang));
        for line in self::finding(finding, lang).lines() {
            let _ = writeln!(out, "  {line}");
        }
        out.push('\n');
    }
    if let Some(failure) = &report.failure {
        let _ = writeln!(out, "{}", header(&failure.finding, lang));
        for line in self::finding(&failure.finding, lang).lines() {
            let _ = writeln!(out, "  {line}");
        }
        if let Some(log) = failure.log.as_deref().filter(|log| !log.trim().is_empty()) {
            let _ = writeln!(out, "  {}", ui(Ui::Log, lang));
            for line in log.lines() {
                let _ = writeln!(out, "  | {line}");
            }
        }
        out.push('\n');
    }
    let plugin = report
        .plugin
        .as_ref()
        .map(|plugin| format!("{} {}", plugin.slug, plugin.version))
        .unwrap_or_default();
    let summary = match report.outcome() {
        Outcome::Ok => {
            let key = match report.command {
                "fetch" => Ui::Fetched,
                "build" => Ui::Built,
                "pack" => Ui::Packed,
                "source" => Ui::Zipped,
                _ => Ui::Passed,
            };
            let file = report
                .artifacts
                .last()
                .map(|artifact| artifact.file.display().to_string())
                .unwrap_or_default();
            format!(
                "✓ {}",
                fill(ui(key, lang), &[("plugin", &plugin), ("file", &file)])
            )
        }
        Outcome::Problems => {
            let count = report.errors().max(1).to_string();
            format!("✗ {}", fill(ui(Ui::Problems, lang), &[("count", &count)]))
        }
        Outcome::Error => format!("✗ {}", ui(Ui::Stopped, lang)),
    };
    let _ = writeln!(out, "{summary}");
    for artifact in &report.artifacts {
        let kind = match artifact.kind {
            "component" => Ui::Component,
            "package" => Ui::Package,
            "source" => Ui::Source,
            _ => Ui::Dependencies,
        };
        let made = fill(
            ui(Ui::Made, lang),
            &[
                ("size", &size(&artifact.size.to_string())),
                ("sha256", &artifact.sha256),
            ],
        );
        let _ = writeln!(
            out,
            "  {}: {} ({made})",
            ui(kind, lang),
            artifact.file.display()
        );
    }
    if let Some(sdk) = &report.sdk {
        let line = fill(
            ui(Ui::SdkHash, lang),
            &[("hash", &sdk.hash), ("files", &sdk.files.to_string())],
        );
        let _ = writeln!(out, "  {line}");
    }
    if matches!(report.command, "check" | "source") && !report.left_out.is_empty() {
        let shown: Vec<&str> = report.left_out.iter().take(8).map(String::as_str).collect();
        let mut names = shown.join(", ");
        if report.left_out.len() > shown.len() {
            let more = (report.left_out.len() - shown.len()).to_string();
            names.push_str(&fill(ui(Ui::AndMore, lang), &[("count", &more)]));
        }
        let _ = writeln!(
            out,
            "  {}",
            fill(ui(Ui::LeftOut, lang), &[("names", &names)])
        );
    }
    let used = &report.used;
    let tools: Vec<String> = [
        ("rustc", &used.rustc),
        ("node", &used.node),
        ("npm", &used.npm),
        ("typescript", &used.typescript),
        ("jco", &used.jco),
        ("componentize-qjs", &used.componentize_qjs),
    ]
    .into_iter()
    .filter_map(|(name, version)| version.as_ref().map(|version| format!("{name} {version}")))
    .collect();
    if !tools.is_empty() {
        let _ = writeln!(
            out,
            "  {}",
            fill(ui(Ui::Tools, lang), &[("tools", &tools.join(", "))])
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODES: &[&str] = &[
        "too_large",
        "not_json",
        "duplicate_key",
        "wrong_type",
        "missing",
        "unknown_field",
        "empty",
        "too_many",
        "too_long",
        "invalid_characters",
        "duplicate",
        "unsupported_schema",
        "unsupported_api",
        "invalid_slug",
        "invalid_version",
        "invalid_kind",
        "invalid_language",
        "unknown_locale",
        "invalid_path",
        "wrong_folder",
        "wrong_file_type",
        "unknown_scope",
        "invalid_host",
        "unknown_placement",
        "invalid_id",
        "unknown_category",
        "invalid_package",
        "build_mismatch",
        "not_account_kind",
        "native_needs_rust",
        "network_without_domains",
        "missing_file",
        "native_not_allowed",
        "scope_not_allowed",
        "min_app_too_low",
        "invalid_svg",
        "no_manifest",
        "unreadable_file",
        "folder_missing",
        "sdk_missing",
        "not_sdk",
        "unreadable_folder",
        "link",
        "unsendable_folder",
        "secret_file",
        "special_file",
        "bad_path",
        "icon_size",
        "icon_not_png",
        "native_not_supported",
        "compiled_left_out",
        "too_many_entries",
        "too_big_uncompressed",
        "account_not_markdown",
        "account_undeclared",
        "account_bad_name",
        "account_too_deep",
        "account_too_many",
        "account_too_large",
        "account_too_much",
        "account_not_text",
        "markdown_hidden",
        "markdown_shell",
        "markdown_shell_block",
        "markdown_mention",
        "markdown_unclosed",
        "markdown_unreadable",
        "markdown_field",
        "no_cargo_toml",
        "cargo_workspace_missing",
        "rust_package_missing",
        "not_cdylib",
        "unreadable_toml",
        "git_dependency",
        "other_source",
        "path_missing",
        "path_outside",
        "no_lockfile",
        "shrinkwrap",
        "unreadable_json",
        "no_package_json",
        "old_lockfile",
        "no_integrity",
        "install_scripts_ignored",
        "dependency_scripts_ignored",
        "tool_version",
        "cargo_config_ignored",
        "npmrc_ignored",
        "rust_toolchain_ignored",
        "sdk_folder_taken",
        "sdk_rewrite_failed",
        "sdk_unreadable",
        "sdk_path_outside",
        "unwritable_folder",
        "cargo_fetch_failed",
        "cargo_vendor_failed",
        "npm_ci_failed",
        "rust_missing",
        "rust_toolchain_missing",
        "rust_version",
        "rust_target_missing",
        "node_missing",
        "node_version",
        "npm_missing",
        "npm_version",
        "vendor_missing",
        "vendor_stale",
        "vendor_platform",
        "build_failed",
        "no_tsconfig",
        "typecheck_failed",
        "sdk_wit_missing",
        "componentize_failed",
        "component_too_large",
        "not_component",
        "node_global",
        "wasi_random",
        "component_import",
        "private_path",
        "package_bad_path",
        "package_duplicate",
    ];

    #[test]
    fn every_code_has_words_in_every_language() {
        for code in CODES {
            let finding = Finding::error(code)
                .file("x")
                .path("/a/0/b")
                .arg("found", "2")
                .arg("max", "1");
            assert!(en::finding(&finding).is_some(), "en {code}");
            assert!(zh_tw::finding(&finding).is_some(), "zh-TW {code}");
            assert!(zh_cn::finding(&finding).is_some(), "zh-CN {code}");
        }
    }

    #[test]
    fn lists_names_as_code() {
        let finding = Finding::error("node_global")
            .arg("global", "setTimeout, setInterval, setImmediate")
            .arg("one", "console");
        let args = Args(&finding);
        assert_eq!(
            args.code_list("global", ", ", " or "),
            "`setTimeout`, `setInterval` or `setImmediate`"
        );
        assert_eq!(args.code_list("one", "、", " 或 "), "`console`");
        assert_eq!(args.code_list("none", ", ", " or "), "");
    }

    #[test]
    fn only_a_page_floats_in_the_wrong_place() {
        let floats_elsewhere = |pointer: &str, names: &str| {
            let finding = Finding::error("unknown_field")
                .path(pointer)
                .arg("names", names);
            Args(&finding).floats_elsewhere()
        };
        assert!(floats_elsewhere("/ui/placements/0", "floating"));
        assert!(!floats_elsewhere("/ui/placements/0", "floating, size"));
        assert!(!floats_elsewhere("/ui/placements/0/floating", "floating"));
        assert!(!floats_elsewhere("", "floating"));
    }

    #[test]
    fn sizes() {
        assert_eq!(size("12"), "12 B");
        assert_eq!(size("2048"), "2.0 KiB");
        assert_eq!(size("5242880"), "5.0 MiB");
    }
}
