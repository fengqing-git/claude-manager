//! `cm plugins`: the plugins from the store on this computer. Their names, versions, reasons
//! and logs come from the store or the plugins themselves, so they are shown as plain text.

use anstyle::Style;
use cm_proto::method;
use cm_proto::{
    ApiError, InstalledPlugin, PLUGIN_RESTORE_DAYS, PluginKind, PluginLogLevel, PluginLogLine,
    PluginLogsQuery, PluginState, PluginTarget, RemovedPlugin,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::plugin_install;
use crate::app::{App, Failure};
use crate::cli::PluginsCommand;
use crate::i18n::Texts;
use crate::output::{BAD, DIM, Table, WARN};

pub(crate) async fn run(app: &mut App, command: PluginsCommand) -> Result<i32, Failure> {
    match command {
        PluginsCommand::List { json } => list(app, json).await,
        PluginsCommand::Install {
            slug,
            accounts,
            yes,
        } => plugin_install::install(app, &slug, &accounts, yes).await,
        PluginsCommand::Uninstall { plugin } => uninstall(app, &plugin).await,
        PluginsCommand::Logs { plugin, lines } => logs(app, &plugin, lines).await,
        PluginsCommand::Mcp => super::plugin_mcp::serve(app).await,
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let installed = app.call::<method::PluginList>(()).await?;
    if json {
        let text = serde_json::to_string_pretty(&installed)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
        return Ok(0);
    }
    let texts = app.texts();
    if installed.plugins.is_empty() {
        println!("{}", texts.get("plugins.none"));
    } else {
        anstream::print!("{}", plugins_table(texts, &installed.plugins).render());
    }
    if !installed.removed.is_empty() {
        let removed = removed_table(texts, &installed.removed, &TimeZone::system());
        anstream::print!("\n{}", removed.render());
    }
    Ok(0)
}

fn plugins_table(texts: Texts, plugins: &[InstalledPlugin]) -> Table {
    let mut table = Table::new(headers(
        texts,
        &[
            "plugins.column.plugin",
            "plugins.column.slug",
            "plugins.column.version",
            "plugins.column.update",
            "plugins.column.level",
            "plugins.column.state",
        ],
    ));
    for plugin in plugins {
        let update = plugin.update.as_ref().map_or_else(
            || "—".to_owned(),
            |update| full_version(&update.version, update.build),
        );
        table.push(vec![
            plain(&plugin.name),
            plain(&plugin.slug),
            full_version(&plugin.version, plugin.build),
            update,
            level_name(texts, plugin.kind).to_owned(),
            state_text(texts, plugin),
        ]);
    }
    table
}

/// Removed plugins, newest first, with the time their data goes for good.
fn removed_table(texts: Texts, removed: &[RemovedPlugin], zone: &TimeZone) -> Table {
    let mut table = Table::new(headers(
        texts,
        &[
            "plugins.column.removed",
            "plugins.column.slug",
            "plugins.column.version",
            "plugins.column.restorable_until",
        ],
    ));
    for plugin in removed {
        table.push(vec![
            plain(&plugin.name),
            plain(&plugin.slug),
            plain(&plugin.version),
            local_time(plugin.restorable_until, zone, "%Y-%m-%d %H:%M"),
        ]);
    }
    table
}

fn headers(texts: Texts, keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| texts.get(key).to_owned()).collect()
}

/// Where a plugin works: in the app for every account, or in the accounts it is attached to.
fn level_name(texts: Texts, kind: PluginKind) -> &'static str {
    texts.get(match kind {
        PluginKind::App => "plugins.level.app",
        PluginKind::Account => "plugins.level.account",
    })
}

/// Its state, then whether the person turned it off and why the blocklist stops it.
fn state_text(texts: Texts, plugin: &InstalledPlugin) -> String {
    let key = match plugin.state {
        PluginState::Running => "plugins.state.running",
        PluginState::Starting => "plugins.state.starting",
        PluginState::Stopped => "plugins.state.stopped",
        PluginState::Failed => "plugins.state.failed",
    };
    let mut parts = vec![texts.get(key).to_owned()];
    if !plugin.enabled {
        parts.push(texts.get("plugins.state.off").to_owned());
    }
    if let Some(block) = &plugin.blocked {
        let reason = plain(&block.reason);
        parts.push(texts.format("plugins.state.blocked", &[("reason", &reason)]));
    }
    parts.join(" · ")
}

/// A version with its build number, such as `1.2.0 (12)`.
pub(super) fn full_version(version: &str, build: u32) -> String {
    format!("{} ({build})", plain(version))
}

/// Text from the store or a plugin on one line, without anything a terminal would act on.
pub(super) fn plain(text: &str) -> String {
    let mut line: String = text
        .chars()
        .filter_map(|character| match character {
            '\t' | '\n' | '\r' => Some(' '),
            character if character.is_control() || is_reordering(character) => None,
            character => Some(character),
        })
        .collect();
    let length = line.trim_end().len();
    line.truncate(length);
    line
}

/// Marks that change the direction of the text around them, which can make one name look like
/// another.
fn is_reordering(character: char) -> bool {
    matches!(
        character,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn local_time(time: Timestamp, zone: &TimeZone, format: &str) -> String {
    time.to_zoned(zone.clone()).strftime(format).to_string()
}

async fn uninstall(app: &mut App, reference: &str) -> Result<i32, Failure> {
    let plugin = find(app, reference).await?;
    let name = plain(&plugin.name);
    app.call::<method::PluginUninstall>(PluginTarget { plugin: plugin.id })
        .await?;
    println!(
        "{}",
        app.texts().format(
            "plugins.uninstalled",
            &[("name", &name), ("days", &PLUGIN_RESTORE_DAYS)]
        )
    );
    Ok(0)
}

async fn logs(app: &mut App, reference: &str, lines: Option<u32>) -> Result<i32, Failure> {
    let plugin = find(app, reference).await?;
    let name = plain(&plugin.name);
    let log = app
        .call::<method::PluginLogs>(PluginLogsQuery {
            plugin: plugin.id,
            lines,
        })
        .await?;
    if log.is_empty() {
        println!(
            "{}",
            app.texts().format("plugins.no_logs", &[("name", &name)])
        );
        return Ok(0);
    }
    let zone = TimeZone::system();
    for line in &log {
        anstream::println!("{}", log_line(line, &zone));
    }
    Ok(0)
}

/// A log line in local time, such as `2026-12-12 14:03:05  WARN   Disk almost full`.
fn log_line(line: &PluginLogLine, zone: &TimeZone) -> String {
    let (style, level) = match line.level {
        PluginLogLevel::Debug => (DIM, "DEBUG"),
        PluginLogLevel::Info => (Style::new(), "INFO"),
        PluginLogLevel::Warn => (WARN, "WARN"),
        PluginLogLevel::Error => (BAD, "ERROR"),
    };
    let time = local_time(line.at, zone, "%Y-%m-%d %H:%M:%S");
    let message = plain(&line.message);
    format!("{time}  {style}{level:<5}{style:#}  {message}")
}

/// An installed plugin by its id or slug.
async fn find(app: &mut App, reference: &str) -> Result<InstalledPlugin, Failure> {
    let installed = app.call::<method::PluginList>(()).await?;
    pick(&installed.plugins, reference)
        .cloned()
        .ok_or_else(|| Failure::Api(ApiError::not_found("plugin", reference)))
}

fn pick<'a>(plugins: &'a [InstalledPlugin], reference: &str) -> Option<&'a InstalledPlugin> {
    let reference = reference.trim();
    plugins
        .iter()
        .find(|plugin| plugin.id == reference)
        .or_else(|| {
            plugins
                .iter()
                .find(|plugin| plugin.slug.eq_ignore_ascii_case(reference))
        })
}

#[cfg(test)]
mod tests {
    use cm_model::Language;
    use cm_proto::{PluginAbilities, PluginBlock, PluginBlockAction, PluginVersion, PublisherTier};

    use super::*;

    fn plugin(slug: &str) -> InstalledPlugin {
        InstalledPlugin {
            id: format!("id-{slug}"),
            slug: slug.to_owned(),
            name: "Weather Helper".to_owned(),
            version: "1.2.0".to_owned(),
            build: 12,
            kind: PluginKind::App,
            native: false,
            tier: PublisherTier::Partner,
            publisher: Some("Acme".to_owned()),
            enabled: true,
            state: PluginState::Running,
            blocked: None,
            accounts: Vec::new(),
            folders: Vec::new(),
            abilities: PluginAbilities::default(),
            placements: Vec::new(),
            update: None,
            maintenance: false,
            installed_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
            failed_update: None,
            updating: false,
            dev: None,
        }
    }

    fn lines(table: &Table) -> Vec<String> {
        anstream::adapter::strip_str(&table.render())
            .to_string()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn lists_each_plugin_with_its_version_update_level_and_state() {
        let mut outdated = plugin("weather-helper");
        outdated.update = Some(PluginVersion {
            version: "1.3.0".to_owned(),
            build: 14,
        });
        let mut stopped = plugin("crew-notes");
        stopped.name = "Crew\u{1b}[2J Notes".to_owned();
        stopped.kind = PluginKind::Account;
        stopped.state = PluginState::Stopped;
        stopped.enabled = false;
        stopped.blocked = Some(PluginBlock {
            action: PluginBlockAction::Disable,
            reason: "Sends\u{7} data away\n".to_owned(),
        });
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let rows = lines(&plugins_table(texts, &[outdated.clone(), stopped.clone()]));
            assert_eq!(rows.len(), 3, "{rows:?}");
            let weather = &rows[1];
            assert!(
                weather.starts_with("Weather Helper  weather-helper"),
                "{weather}"
            );
            assert!(weather.contains("1.2.0 (12)  1.3.0 (14)"), "{weather}");
            assert!(
                weather.contains(texts.get("plugins.level.app")),
                "{weather}"
            );
            assert!(
                weather.ends_with(texts.get("plugins.state.running")),
                "{weather}"
            );
            let crew = &rows[2];
            assert!(crew.starts_with("Crew[2J Notes"), "{crew}");
            assert!(crew.contains("1.2.0 (12)  —"), "{crew}");
            assert!(crew.contains(texts.get("plugins.level.account")), "{crew}");
            let state = format!(
                "{} · {} · {}",
                texts.get("plugins.state.stopped"),
                texts.get("plugins.state.off"),
                texts.format("plugins.state.blocked", &[("reason", &"Sends data away")])
            );
            assert!(crew.ends_with(&state), "{crew}");
        }
    }

    #[test]
    fn removed_plugins_say_until_when_they_can_be_restored() {
        let removed = RemovedPlugin {
            id: "id-old-thing".to_owned(),
            slug: "old-thing".to_owned(),
            name: "Old Thing".to_owned(),
            version: "0.9.1".to_owned(),
            removed_at: "2026-12-12T08:00:00Z".parse().unwrap(),
            restorable_until: "2026-12-19T08:30:00Z".parse().unwrap(),
        };
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let rows = lines(&removed_table(
                texts,
                std::slice::from_ref(&removed),
                &TimeZone::UTC,
            ));
            assert!(
                rows[0].starts_with(texts.get("plugins.column.removed")),
                "{rows:?}"
            );
            assert!(
                rows[1].starts_with("Old Thing  old-thing  0.9.1"),
                "{rows:?}"
            );
            assert!(rows[1].ends_with("2026-12-19 08:30"), "{rows:?}");
        }
    }

    fn slug_of<'a>(plugins: &'a [InstalledPlugin], reference: &str) -> Option<&'a str> {
        pick(plugins, reference).map(|plugin| plugin.slug.as_str())
    }

    #[test]
    fn a_plugin_is_named_by_its_id_or_its_slug() {
        let plugins = [plugin("weather-helper"), plugin("crew-notes")];
        assert_eq!(slug_of(&plugins, "id-crew-notes"), Some("crew-notes"));
        assert_eq!(slug_of(&plugins, "weather-helper"), Some("weather-helper"));
        assert_eq!(
            slug_of(&plugins, " Weather-Helper "),
            Some("weather-helper")
        );
        assert_eq!(slug_of(&plugins, "weather"), None);
        assert_eq!(slug_of(&[], "weather-helper"), None);
    }

    #[test]
    fn plain_text_keeps_nothing_a_terminal_would_act_on() {
        assert_eq!(
            plain("Weather\u{1b}[31m Helper\u{9b}0m"),
            "Weather[31m Helper0m"
        );
        assert_eq!(plain("line one\nline two\t\r\n"), "line one line two");
        assert_eq!(plain("天氣\u{7f}小幫手\u{0}"), "天氣小幫手");
        assert_eq!(plain("abc\u{202e}fed\u{2066}"), "abcfed");
    }

    #[test]
    fn log_lines_show_local_time_level_and_plain_text() {
        let line = PluginLogLine {
            at: "2026-12-12T14:03:05Z".parse().unwrap(),
            level: PluginLogLevel::Warn,
            message: "\u{1b}]0;owned\u{7}disk\u{9b}2J almost full\r\nretrying\tsoon".to_owned(),
        };
        let shown = anstream::adapter::strip_str(&log_line(&line, &TimeZone::UTC)).to_string();
        assert_eq!(
            shown,
            "2026-12-12 14:03:05  WARN   ]0;owneddisk2J almost full  retrying soon"
        );
        let info = PluginLogLine {
            level: PluginLogLevel::Info,
            message: "ready".to_owned(),
            ..line
        };
        let shown = anstream::adapter::strip_str(&log_line(&info, &TimeZone::UTC)).to_string();
        assert_eq!(shown, "2026-12-12 14:03:05  INFO   ready");
    }
}
