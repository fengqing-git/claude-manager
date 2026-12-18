//! `cm-plugin check`: everything the store and the app would refuse, found before the plugin
//! leaves its folder. The manifest's problems carry the store's codes and JSON Pointers; the
//! files it names, the account text, the dependencies and the folder itself are checked too.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::Options;
use crate::account::{self, Problem as AccountProblem, Refusal};
use crate::deps;
use crate::folder::{self, Listing, RefusedWhy};
use crate::manifest::{self, Detail, Kind, Manifest, Problem, locate};
use crate::png;
use crate::report::{Finding, Plugin, Report, Severity};
use crate::sdk::{Sdk, SdkError};
use crate::stage::{self, Content, Staged};
use crate::svg;
use crate::text;

/// The largest description, in bytes.
pub const MAX_DESCRIPTION: usize = 64 * 1024;

/// What `check` read, for the commands that go on from it.
#[derive(Debug)]
pub struct Checked {
    pub root: PathBuf,
    pub listing: Listing,
    pub manifest: Option<Manifest>,
    pub sdk: Option<Sdk>,
    pub staged: Option<Staged>,
}

/// Checks the plugin in `folder`, leaving the folders in `skip` (cm-plugin's own output) out.
/// `None` when it could not even be read.
pub fn run(
    folder: &Path,
    options: &Options,
    skip: &[PathBuf],
    report: &mut Report,
) -> Option<Checked> {
    let root = match fs::canonicalize(folder) {
        Ok(root) if root.is_dir() => root,
        _ => {
            report.fail(
                Finding::error("folder_missing").arg("folder", folder.display().to_string()),
                None,
            );
            return None;
        }
    };
    report.folder.clone_from(&root);
    let sdk = match &options.sdk {
        None => None,
        Some(path) => match Sdk::open(path) {
            Ok(sdk) => Some(sdk),
            Err(error) => {
                let code = match error {
                    SdkError::Missing => "sdk_missing",
                    SdkError::NotSdk => "not_sdk",
                };
                report.fail(
                    Finding::error(code).arg("folder", path.display().to_string()),
                    None,
                );
                return None;
            }
        },
    };
    let listing = match folder::list(&root, skip) {
        Ok(listing) => listing,
        Err(error) => {
            report.fail(
                Finding::error("unreadable_folder").arg("error", error.to_string()),
                None,
            );
            return None;
        }
    };
    report.left_out = listing
        .hidden
        .iter()
        .chain(&listing.output)
        .cloned()
        .collect();
    report.left_out.sort_unstable();
    // Compiled files are never part of a source, so the store's package will not have them.
    for path in &listing.output {
        let packed = path.starts_with("ui/") || path.starts_with("assets/");
        if packed && !path.ends_with('/') {
            report
                .findings
                .push(Finding::new("compiled_left_out", Severity::Warning).file(path.clone()));
        }
    }
    let read = |path: &str| fs::read(folder::on_disk(&root, path));
    let manifest = read_manifest(&listing, &read, report);
    for refused in &listing.refused {
        let code = match refused.why {
            RefusedWhy::Link => "link",
            RefusedWhy::Special => "special_file",
            RefusedWhy::Name => "bad_path",
        };
        report
            .findings
            .push(Finding::error(code).file(refused.path.clone()));
    }
    let mut checked = Checked {
        root: root.clone(),
        listing,
        manifest: None,
        sdk,
        staged: None,
    };
    let Some(manifest) = manifest else {
        return Some(checked);
    };
    report.plugin = Some(Plugin {
        slug: manifest.slug.clone(),
        version: manifest.version.to_string(),
        kind: manifest.kind.as_str(),
        language: manifest.language.as_str(),
    });
    named_files(&manifest, &checked.listing, &read, report);
    if manifest.kind == Kind::Account {
        account_text(&manifest, &checked.listing, &read, report);
    }
    if manifest.native {
        report
            .findings
            .push(Finding::new("native_not_supported", Severity::Warning).path("/native"));
    }
    let found = deps::check(&deps::Input {
        root: &root,
        listing: &checked.listing,
        manifest: &manifest,
        sdk: checked.sdk.as_ref(),
        read: &read,
    });
    report.findings.extend(found.findings.iter().cloned());
    match stage::stage(&root, &checked.listing, &found, checked.sdk.as_ref()) {
        Ok(staged) => {
            limits(&staged, report);
            report.sdk.clone_from(&staged.sdk);
            checked.staged = Some(staged);
        }
        Err(finding) => report.findings.push(finding),
    }
    checked.manifest = Some(manifest);
    Some(checked)
}

fn read_manifest(
    listing: &Listing,
    read: &dyn Fn(&str) -> std::io::Result<Vec<u8>>,
    report: &mut Report,
) -> Option<Manifest> {
    if !listing.has_file(manifest::FILE) {
        let mut finding = Finding::error("no_manifest").file(manifest::FILE).path("");
        let nested = listing.files.iter().find(|file| {
            file.path.ends_with(&format!("/{}", manifest::FILE))
                && file.path.matches('/').count() == 1
        });
        if let Some(nested) = nested {
            finding = finding.arg("found", nested.path.clone());
        }
        report.findings.push(finding);
        return None;
    }
    let bytes = match read(manifest::FILE) {
        Ok(bytes) => bytes,
        Err(error) => {
            report.findings.push(
                Finding::error("unreadable_file")
                    .file(manifest::FILE)
                    .arg("error", error.to_string()),
            );
            return None;
        }
    };
    match manifest::parse(&bytes) {
        Ok(manifest) => Some(manifest),
        Err(problems) => {
            let lines = locate::lines(&String::from_utf8_lossy(&bytes));
            for problem in &problems {
                report.findings.push(manifest_finding(problem, &lines));
            }
            None
        }
    }
}

/// A problem of the manifest as a finding, with the line it is on.
pub fn manifest_finding(problem: &Problem, lines: &BTreeMap<String, usize>) -> Finding {
    let mut finding = Finding::error(problem.code.as_str())
        .file(manifest::FILE)
        .path(problem.path.clone());
    if let Some(line) = locate::line(lines, &problem.path) {
        finding = finding.line(line);
    }
    match &problem.detail {
        None | Some(Detail::NotText) => finding,
        Some(Detail::Names(names)) => finding.arg("names", names.join(", ")),
        Some(Detail::Count { found, max }) => finding
            .arg("found", found.to_string())
            .arg("max", max.to_string()),
        Some(Detail::Range { min, max }) => finding
            .arg("min", min.to_string())
            .arg("max", max.to_string()),
        Some(Detail::Character {
            character,
            line,
            column,
        }) => character_args(finding, *character, *column).arg("text_line", line.to_string()),
        Some(Detail::Svg(error)) => svg_args(finding, error),
    }
}

fn character_args(finding: Finding, character: char, column: usize) -> Finding {
    finding
        .arg("character", text::code_point(character))
        .arg("kind", text::kind_name(text::kind(character)))
        .arg("column", column.to_string())
}

fn svg_args(finding: Finding, error: &svg::SvgError) -> Finding {
    let mut finding = finding.arg("rule", svg_rule(error.rule));
    if error.line > 0 {
        finding = finding.line(error.line);
    }
    if let Some(name) = &error.name {
        finding = finding.arg("name", name.clone());
    }
    finding
}

fn svg_rule(rule: svg::Rule) -> &'static str {
    match rule {
        svg::Rule::TooLarge => "too_large",
        svg::Rule::TooDeep => "too_deep",
        svg::Rule::NotUtf8 => "not_utf8",
        svg::Rule::Malformed => "malformed",
        svg::Rule::Declaration => "declaration",
        svg::Rule::Reference => "reference",
        svg::Rule::Root => "root",
        svg::Rule::Element => "element",
        svg::Rule::Attribute => "attribute",
        svg::Rule::Value => "value",
        svg::Rule::Text => "text",
    }
}

/// The files the manifest names: there, and the descriptions and the icon as the store reads them.
fn named_files(
    manifest: &Manifest,
    listing: &Listing,
    read: &dyn Fn(&str) -> std::io::Result<Vec<u8>>,
    report: &mut Report,
) {
    for (pointer, path) in manifest.files() {
        if !listing.has_file(path) {
            report.findings.push(
                Finding::error("missing_file")
                    .file(path.to_owned())
                    .path(pointer),
            );
        }
    }
    for (language, path) in &manifest.description {
        if !listing.has_file(path) {
            continue;
        }
        let pointer = format!("/description/{language}");
        let Ok(bytes) = read(path) else {
            continue;
        };
        if bytes.len() > MAX_DESCRIPTION {
            report.findings.push(
                Finding::error("too_long")
                    .file(path.clone())
                    .path(pointer)
                    .arg("bytes", bytes.len().to_string())
                    .arg("max_bytes", MAX_DESCRIPTION.to_string()),
            );
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            report.findings.push(
                Finding::error("invalid_characters")
                    .file(path.clone())
                    .path(pointer)
                    .arg("not_text", "yes"),
            );
            continue;
        };
        if let Some(position) = text::first_refused(&text, text::is_description_character) {
            report.findings.push(character_args(
                Finding::error("invalid_characters")
                    .file(path.clone())
                    .path(pointer)
                    .line(position.line),
                position.character,
                position.column,
            ));
        }
    }
    if !listing.has_file(&manifest.icon) {
        return;
    }
    let Ok(bytes) = read(&manifest.icon) else {
        return;
    };
    let finding = |code: &'static str| {
        Finding::error(code)
            .file(manifest.icon.clone())
            .path("/icon")
    };
    match manifest::names::extension(&manifest.icon).as_deref() {
        Some("svg") => {
            if let Err(error) = svg::check(&bytes) {
                report
                    .findings
                    .push(svg_args(finding("invalid_svg"), &error));
            }
        }
        Some("png") => match png::size(&bytes) {
            Some((png::ICON_SIZE, png::ICON_SIZE)) => {}
            Some((width, height)) => report.findings.push(
                finding("icon_size")
                    .arg("found", format!("{width} × {height}"))
                    .arg("size", png::ICON_SIZE.to_string()),
            ),
            None => report.findings.push(finding("icon_not_png")),
        },
        _ => {}
    }
}

/// What an account plugin gives its accounts' Claude, as the app checks it when installing.
fn account_text(
    manifest: &Manifest,
    listing: &Listing,
    read: &dyn Fn(&str) -> std::io::Result<Vec<u8>>,
    report: &mut Report,
) {
    let declared = manifest.account.clone().unwrap_or_default();
    let files: Vec<account::SourceFile> = listing
        .files
        .iter()
        .filter(|file| {
            account::FOLDERS
                .iter()
                .any(|folder| file.path.starts_with(&format!("{folder}/")))
        })
        .map(|file| account::SourceFile {
            path: file.path.clone(),
            size: file.size,
        })
        .collect();
    let problems = match account::check(&files, &declared, read) {
        Ok(problems) => problems,
        Err(error) => {
            report
                .findings
                .push(Finding::error("unreadable_file").arg("error", error.to_string()));
            return;
        }
    };
    for problem in problems {
        report.findings.push(account_finding(problem));
    }
}

fn account_finding(problem: AccountProblem) -> Finding {
    match problem {
        AccountProblem::NotMarkdown(path) => Finding::error("account_not_markdown").file(path),
        AccountProblem::Undeclared(path) => Finding::error("account_undeclared").file(path),
        AccountProblem::Name(path) => Finding::error("account_bad_name").file(path),
        AccountProblem::TooDeep(path) => Finding::error("account_too_deep")
            .file(path)
            .arg("max", account::MAX_DEPTH.to_string()),
        AccountProblem::TooMany { found } => Finding::error("account_too_many")
            .arg("found", found.to_string())
            .arg("max", account::MAX_ENTRIES.to_string()),
        AccountProblem::TooLarge { path, size } => Finding::error("account_too_large")
            .file(path)
            .arg("bytes", size.to_string())
            .arg("max_bytes", account::MAX_FILE.to_string()),
        AccountProblem::TooMuch { total } => Finding::error("account_too_much")
            .arg("bytes", total.to_string())
            .arg("max_bytes", account::MAX_TOTAL.to_string()),
        AccountProblem::NotText(path) => Finding::error("account_not_text").file(path),
        AccountProblem::Refused {
            path,
            kind,
            refusal,
        } => {
            let line = refusal.line();
            let finding = match refusal {
                Refusal::Hidden {
                    column, character, ..
                } => character_args(Finding::error("markdown_hidden"), character, column),
                Refusal::Shell { .. } => Finding::error("markdown_shell"),
                Refusal::ShellBlock { .. } => Finding::error("markdown_shell_block"),
                Refusal::Mention { .. } => Finding::error("markdown_mention"),
                Refusal::Unclosed { .. } => Finding::error("markdown_unclosed"),
                Refusal::Unreadable { .. } => Finding::error("markdown_unreadable"),
                Refusal::Field { name, .. } => {
                    let allowed = match kind {
                        account::Kind::Agent => account::AGENT_FIELDS,
                        _ => account::SKILL_FIELDS,
                    };
                    Finding::error("markdown_field")
                        .arg("name", name)
                        .arg("allowed", allowed.join(", "))
                }
            };
            finding
                .file(path)
                .line(line)
                .arg("kind", account_kind(kind))
        }
    }
}

fn account_kind(kind: account::Kind) -> &'static str {
    match kind {
        account::Kind::Skill | account::Kind::SkillFile => "skill",
        account::Kind::Command => "command",
        account::Kind::Agent => "agent",
    }
}

/// What a source zip may hold.
fn limits(staged: &Staged, report: &mut Report) {
    let count = staged.files.len();
    if count > folder::MAX_SOURCE_FILES {
        report.findings.push(
            Finding::error("too_many_entries")
                .arg("found", count.to_string())
                .arg("max", folder::MAX_SOURCE_FILES.to_string()),
        );
    }
    let unpacked: u64 = staged
        .files
        .values()
        .map(|content| match content {
            Content::Disk(file) => fs::metadata(file).map_or(0, |meta| meta.len()),
            Content::Bytes(bytes) => bytes.len() as u64,
        })
        .sum();
    if unpacked > folder::MAX_SOURCE_UNPACKED {
        report.findings.push(
            Finding::error("too_big_uncompressed")
                .arg("bytes", unpacked.to_string())
                .arg("max_bytes", folder::MAX_SOURCE_UNPACKED.to_string()),
        );
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
