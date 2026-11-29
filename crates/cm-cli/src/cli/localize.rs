//! Help in the user's language. English comes from the doc comments on the command
//! definitions; every other language from a table keyed by command path (`cm.folder.add`)
//! and, for arguments, `path:argument` (`cm.folder.add:replace`). Entries starting with `@`
//! hold the words clap itself adds, such as headings and the built-in `--help`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use clap::{Arg, Command, CommandFactory};
use cm_model::Language;

use super::Cli;

const ZH_TW: &str = include_str!("../../locales/help.zh-TW.json");
const ZH_CN: &str = include_str!("../../locales/help.zh-CN.json");
const JA: &str = include_str!("../../locales/help.ja.json");
const ROOT: &str = "cm";

type Table = BTreeMap<String, String>;

/// The translated help table, or `None` for English, which the definitions hold.
fn source(language: Language) -> Option<&'static str> {
    match language {
        Language::En => None,
        Language::ZhTw => Some(ZH_TW),
        Language::ZhCn => Some(ZH_CN),
        Language::Ja => Some(JA),
    }
}

fn table(language: Language, source: &'static str) -> &'static Table {
    static TABLES: [OnceLock<Table>; Language::ALL.len()] =
        [const { OnceLock::new() }; Language::ALL.len()];
    // The embedded tables are checked by tests; a missing entry leaves the English text.
    TABLES[language as usize].get_or_init(|| serde_json::from_str(source).unwrap_or_default())
}

/// The whole command line definition, built, with help in `language`.
pub(crate) fn command(language: Language, bin_name: &str) -> Command {
    let mut command = Cli::command().bin_name(bin_name.to_owned());
    match source(language) {
        None => {
            command.build();
            command
        }
        Some(source) => {
            let table = table(language, source);
            let mut command = translate(command, ROOT, table);
            // Building adds `--help`, `--version`, and `help`, which are translated after.
            command.build();
            translate_built_ins(command, table)
        }
    }
}

fn translate(mut command: Command, path: &str, table: &Table) -> Command {
    if let Some(about) = table.get(path) {
        command = command.about(about.clone()).long_about(None);
    }
    if let Some(after) = table.get(&format!("{path}.after")) {
        command = command.after_help(after.clone());
    }
    command = command.mut_args(|arg| match table.get(&format!("{path}:{}", arg.get_id())) {
        Some(help) => arg.help(help.clone()).long_help(None),
        None => arg,
    });
    for name in subcommand_names(&command) {
        let child = format!("{path}.{name}");
        command = command.mut_subcommand(&name, |subcommand| translate(subcommand, &child, table));
    }
    command
}

fn translate_built_ins(mut command: Command, table: &Table) -> Command {
    let text = |key: &str| table.get(key).cloned().unwrap_or_default();
    if has_arg(&command, "help") {
        command = command.mut_arg("help", |arg| {
            if arg.get_long_help().is_some() {
                arg.help(text("@help.short")).long_help(text("@help.long"))
            } else {
                arg.help(text("@help"))
            }
        });
    }
    if has_arg(&command, "version") {
        command = command.mut_arg("version", |arg| arg.help(text("@version")));
    }
    if command.get_name() == "help" {
        command = command.about(text("@help.command"));
        if has_arg(&command, "subcommand") {
            command = command.mut_arg("subcommand", |arg| arg.help(text("@help.subcommand")));
        }
    }
    let template = template(&command, table);
    command = command.help_template(template);
    for name in subcommand_names(&command) {
        command =
            command.mut_subcommand(&name, |subcommand| translate_built_ins(subcommand, table));
    }
    command
}

/// clap's own layout, with headings from the table: clap would add an ASCII colon to them.
fn template(command: &Command, table: &Table) -> String {
    let heading = |key: &str| table.get(key).map_or("", String::as_str);
    let is_visible = |arg: &&Arg| !arg.is_hide_set();
    let mut sections = Vec::new();
    if command
        .get_subcommands()
        .any(|subcommand| !subcommand.is_hide_set())
    {
        sections.push(format!("{}\n{{subcommands}}", heading("@heading.commands")));
    }
    if command.get_positionals().any(|arg| is_visible(&arg)) {
        sections.push(format!(
            "{}\n{{positionals}}",
            heading("@heading.arguments")
        ));
    }
    if command
        .get_arguments()
        .any(|arg| !arg.is_positional() && is_visible(&arg))
    {
        sections.push(format!("{}\n{{options}}", heading("@heading.options")));
    }
    let mut template = format!(
        "{{before-help}}{{about-with-newline}}\n{}{{usage}}",
        heading("@heading.usage")
    );
    if !sections.is_empty() {
        template.push_str("\n\n");
        template.push_str(&sections.join("\n\n"));
    }
    template.push_str("{after-help}");
    template
}

fn subcommand_names(command: &Command) -> Vec<String> {
    command
        .get_subcommands()
        .map(|subcommand| subcommand.get_name().to_owned())
        .collect()
}

fn has_arg(command: &Command, id: &str) -> bool {
    command.get_arguments().any(|arg| arg.get_id() == id)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Every help text the English definitions have, under its table key.
    fn english_keys(command: &Command, path: &str, keys: &mut BTreeSet<String>) {
        if command.get_about().is_some() {
            keys.insert(path.to_owned());
        }
        if command.get_after_help().is_some() {
            keys.insert(format!("{path}.after"));
        }
        for arg in command.get_arguments() {
            if arg.get_help().is_some() {
                keys.insert(format!("{path}:{}", arg.get_id()));
            }
        }
        for subcommand in command.get_subcommands() {
            english_keys(
                subcommand,
                &format!("{path}.{}", subcommand.get_name()),
                keys,
            );
        }
    }

    #[test]
    fn every_help_text_has_a_translation_and_no_translation_is_stale() {
        let mut expected = BTreeSet::new();
        english_keys(&Cli::command(), ROOT, &mut expected);
        let zh_tw: Table = serde_json::from_str(ZH_TW).expect("the table is valid JSON");
        let built_ins: BTreeSet<&String> =
            zh_tw.keys().filter(|key| key.starts_with('@')).collect();
        for &language in Language::ALL {
            let Some(source) = source(language) else {
                continue;
            };
            let table: Table = serde_json::from_str(source).expect("the table is valid JSON");
            let translated: BTreeSet<String> = table
                .keys()
                .filter(|key| !key.starts_with('@'))
                .cloned()
                .collect();
            let missing: Vec<_> = expected.difference(&translated).collect();
            let stale: Vec<_> = translated.difference(&expected).collect();
            assert!(
                missing.is_empty(),
                "{language} missing translations: {missing:?}"
            );
            assert!(
                stale.is_empty(),
                "{language} translations of nothing: {stale:?}"
            );
            assert_eq!(
                table
                    .keys()
                    .filter(|key| key.starts_with('@'))
                    .collect::<BTreeSet<_>>(),
                built_ins,
                "{language} words clap adds"
            );
            for (key, text) in &table {
                assert!(
                    !text.contains([',', ';', '!', '?', '(', ')']),
                    "{language} {key}: {text}"
                );
                assert!(
                    !text.ends_with('。') || key.ends_with(".after"),
                    "{language} {key}: {text}"
                );
            }
        }
    }

    fn help(language: Language, path: &[&str]) -> String {
        let mut command = command(language, "cm");
        let mut current = &mut command;
        for name in path {
            current = current
                .find_subcommand_mut(name)
                .unwrap_or_else(|| panic!("no subcommand {name}"));
        }
        current.render_long_help().to_string()
    }

    #[test]
    fn help_reads_well_in_both_languages() {
        for (name, path) in [
            ("root", &[][..]),
            ("shortcuts-install", &["shortcuts", "install"][..]),
            ("folder-add", &["folder", "add"][..]),
            ("proxy-add", &["proxy", "add"][..]),
            ("doctor", &["doctor"][..]),
            ("backup-restore", &["backup", "restore"][..]),
            ("create", &["create"][..]),
            ("edit", &["edit"][..]),
        ] {
            insta::assert_snapshot!(format!("{name}-en"), help(Language::En, path));
            insta::assert_snapshot!(format!("{name}-zh-TW"), help(Language::ZhTw, path));
        }
    }

    #[test]
    fn every_translated_definition_still_parses() {
        for &language in Language::ALL {
            command(language, "cm").debug_assert();
            let matches = command(language, "cm")
                .try_get_matches_from(["cm", "folder", "add", ".", "--replace"])
                .unwrap();
            assert!(matches.subcommand_matches("folder").is_some(), "{language}");
        }
    }

    #[test]
    fn the_translated_definition_still_parses() {
        command(Language::ZhTw, "cm").debug_assert();
        let matches = command(Language::ZhTw, "cm")
            .try_get_matches_from(["cm", "folder", "add", ".", "--replace"])
            .unwrap();
        assert!(matches.subcommand_matches("folder").is_some());
        let error = command(Language::ZhTw, "cm")
            .try_get_matches_from(["cm", "--help"])
            .unwrap_err();
        assert!(error.to_string().contains("用法："));
    }
}
