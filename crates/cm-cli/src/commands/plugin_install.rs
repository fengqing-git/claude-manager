//! `cm plugins install`: what the plugin will do, as the app's install panel shows it, then the
//! install itself with its progress.

use std::io::IsTerminal;
use std::time::Duration;

use cm_proto::method;
use cm_proto::{
    ApiError, ErrorCode, Event, InstallPlugin, InstanceView, PluginKind, PluginPhase,
    PluginProgress, PluginSlug, PreviewPlugin,
};
use indicatif::{HumanBytes, ProgressBar, ProgressDrawTarget, ProgressStyle};

use super::plugin_panel::panel;
use super::plugins::plain;
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::i18n::Texts;
use crate::output::print_error;
use crate::signals::{SignalKind, signal};
use crate::terminal::confirm;

const TICK: Duration = Duration::from_millis(100);
/// The exit status after Ctrl-C, as shells report a SIGINT.
const INTERRUPTED: i32 = 130;

/// Shows the install panel, asks unless `yes`, then installs and shows the progress until the
/// plugin runs.
pub(super) async fn install(
    app: &mut App,
    slug: &str,
    references: &[String],
    yes: bool,
) -> Result<i32, Failure> {
    // Connecting first switches to the language the user picked.
    app.client().await?;
    let texts = app.texts();
    let request = PreviewPlugin {
        slug: slug.to_owned(),
        version: None,
        language: Some(texts.language()),
    };
    let preview = app.call::<method::PluginPreviewGet>(request).await?;
    let name = plain(&preview.name);
    anstream::print!("{}", panel(texts, &preview));
    if let Some(block) = &preview.blocked {
        let error = ApiError::new(ErrorCode::PluginBlocked, "the blocklist stops this version");
        print_error(texts, &error);
        let reason = plain(&block.reason);
        eprintln!(
            "{}",
            texts.format("plugins.block_reason", &[("reason", &reason)])
        );
        return Err(Failure::Exit(MANAGER_ERROR));
    }
    if let Some(problem) = account_problem(texts, preview.kind, &name, !references.is_empty()) {
        return Err(Failure::Message(problem));
    }
    let accounts = find_accounts(app, references).await?;
    if !yes {
        ask(texts, &name, &accounts)?;
    }
    let request = InstallPlugin {
        slug: preview.slug.clone(),
        package: preview.package.clone(),
        accounts: accounts.iter().map(|view| view.instance.id).collect(),
        // The person picks the folders of a plugin's conversations in the app.
        folders: Vec::new(),
    };
    let client = app.client().await?;
    let mut interrupt =
        signal(SignalKind::Interrupt).map_err(|error| Failure::Message(error.to_string()))?;
    // Subscribing first, so no progress is missed.
    let mut events = client.subscribe(None).await?;
    let spinner = Spinner::new(texts, &name);
    let installing = client.call::<method::PluginInstall>(request);
    tokio::pin!(installing);
    let (mut is_listening, mut is_cancelled) = (true, false);
    let answer = loop {
        tokio::select! {
            answer = &mut installing => break answer,
            event = events.next_event(), if is_listening => {
                match event {
                    Some(Event::PluginProgress(progress)) if progress.slug == preview.slug => {
                        spinner.show(&progress);
                    }
                    Some(_) => {}
                    // The install's answer tells what became of the connection.
                    None => is_listening = false,
                }
            }
            _ = interrupt.recv(), if !is_cancelled => {
                is_cancelled = true;
                // The install goes on in the daemon unless it is cancelled there.
                let slug = PluginSlug { slug: preview.slug.clone() };
                client.call::<method::PluginCancel>(slug).await?;
            }
        }
    };
    spinner.finish();
    match answer {
        Ok(()) => {
            println!("{}", installed(texts, &name, &preview.version, &accounts));
            Ok(0)
        }
        Err(error) if is_cancelled && error.code == ErrorCode::Cancelled => {
            eprintln!("{}", texts.format("plugins.cancelled", &[("name", &name)]));
            Ok(INTERRUPTED)
        }
        // The store has another package than the one shown; the panel must be shown again.
        Err(error) if error.code == ErrorCode::Conflict => {
            let text = texts.format("plugins.install_conflict", &[("name", &name)]);
            Err(Failure::Message(text))
        }
        Err(error) => Err(error.into()),
    }
}

/// Why `--account` doesn't fit the plugin: one that works in accounts needs at least one, and
/// one that works in the app takes none.
fn account_problem(
    texts: Texts,
    kind: PluginKind,
    name: &str,
    has_accounts: bool,
) -> Option<String> {
    let key = match (kind, has_accounts) {
        (PluginKind::Account, false) => "plugins.needs_account",
        (PluginKind::App, true) => "plugins.app_level",
        _ => return None,
    };
    Some(texts.format(key, &[("name", &name)]))
}

/// The accounts named, looked up as other commands look them up; one named twice counts once.
async fn find_accounts(app: &mut App, references: &[String]) -> Result<Vec<InstanceView>, Failure> {
    let mut found: Vec<InstanceView> = Vec::new();
    for reference in references {
        let view = super::accounts::get(app, reference).await?;
        if !found
            .iter()
            .any(|known| known.instance.id == view.instance.id)
        {
            found.push(view);
        }
    }
    Ok(found)
}

/// Asks before installing; no, the default, installs nothing.
fn ask(texts: Texts, name: &str, accounts: &[InstanceView]) -> Result<(), Failure> {
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return Err(Failure::Message(texts.get("plugins.needs_yes").to_owned()));
    }
    let question = if accounts.is_empty() {
        texts.format("plugins.install_prompt", &[("name", &name)])
    } else {
        let names = account_names(accounts);
        texts.format(
            "plugins.install_prompt_accounts",
            &[("name", &name), ("accounts", &names)],
        )
    };
    let accepted =
        confirm(&question, false).map_err(|error| Failure::Message(error.to_string()))?;
    if accepted {
        Ok(())
    } else {
        Err(Failure::Exit(MANAGER_ERROR))
    }
}

/// The line that says it worked, naming the accounts of an account-level plugin.
fn installed(texts: Texts, name: &str, version: &str, accounts: &[InstanceView]) -> String {
    let version = plain(version);
    if accounts.is_empty() {
        return texts.format(
            "plugins.installed",
            &[("name", &name), ("version", &version)],
        );
    }
    let names = account_names(accounts);
    texts.format(
        "plugins.installed_in",
        &[("name", &name), ("version", &version), ("accounts", &names)],
    )
}

fn account_names(accounts: &[InstanceView]) -> String {
    let names: Vec<String> = accounts
        .iter()
        .map(|view| view.instance.name.to_string())
        .collect();
    names.join(", ")
}

/// The install's phase on stderr, when stderr is a terminal.
struct Spinner {
    bar: Option<ProgressBar>,
    texts: Texts,
    name: String,
}

impl Spinner {
    fn new(texts: Texts, name: &str) -> Self {
        let bar = std::io::stderr().is_terminal().then(|| {
            let bar = ProgressBar::with_draw_target(None, ProgressDrawTarget::stderr());
            bar.set_style(ProgressStyle::default_spinner());
            bar.set_message(texts.format("plugins.progress.start", &[("name", &name)]));
            bar.enable_steady_tick(TICK);
            bar
        });
        Self {
            bar,
            texts,
            name: name.to_owned(),
        }
    }

    fn show(&self, progress: &PluginProgress) {
        if let Some(bar) = &self.bar {
            bar.set_message(progress_text(self.texts, &self.name, progress));
        }
    }

    /// Removes the spinner line.
    fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The phase, with the bytes received so far while downloading.
fn progress_text(texts: Texts, name: &str, progress: &PluginProgress) -> String {
    let phase = match progress.phase {
        PluginPhase::Downloading if progress.total_bytes > 0 => texts.format(
            "plugins.phase.downloading_bytes",
            &[
                ("received", &HumanBytes(progress.received_bytes)),
                ("total", &HumanBytes(progress.total_bytes)),
            ],
        ),
        phase => texts.get(phase_key(phase)).to_owned(),
    };
    texts.format("plugins.progress", &[("name", &name), ("phase", &phase)])
}

fn phase_key(phase: PluginPhase) -> &'static str {
    match phase {
        PluginPhase::Downloading => "plugins.phase.downloading",
        PluginPhase::Verifying => "plugins.phase.verifying",
        PluginPhase::Unpacking => "plugins.phase.unpacking",
        PluginPhase::Preparing => "plugins.phase.preparing",
        PluginPhase::Starting => "plugins.phase.starting",
    }
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    #[test]
    fn accounts_are_named_only_for_plugins_that_work_in_accounts() {
        for &language in Language::ALL {
            let texts = Texts::new(language);
            assert_eq!(account_problem(texts, PluginKind::App, "W", false), None);
            assert_eq!(account_problem(texts, PluginKind::Account, "N", true), None);
            for (kind, has_accounts) in [(PluginKind::Account, false), (PluginKind::App, true)] {
                let problem = account_problem(texts, kind, "Notes", has_accounts).unwrap();
                assert!(problem.contains("Notes"), "{problem}");
                assert!(problem.contains("--account"), "{problem}");
            }
        }
    }

    fn progress(phase: PluginPhase, received_bytes: u64, total_bytes: u64) -> PluginProgress {
        PluginProgress {
            slug: "weather-helper".to_owned(),
            phase,
            received_bytes,
            total_bytes,
        }
    }

    #[test]
    fn progress_shows_the_phase_and_the_bytes_while_downloading() {
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let downloading = progress(PluginPhase::Downloading, 1024 * 1024, 3 * 1024 * 1024);
            let text = progress_text(texts, "Weather", &downloading);
            assert!(text.contains("Weather"), "{text}");
            for bytes in [1024 * 1024, 3 * 1024 * 1024] {
                assert!(text.contains(&HumanBytes(bytes).to_string()), "{text}");
            }
            for phase in [
                PluginPhase::Downloading,
                PluginPhase::Verifying,
                PluginPhase::Unpacking,
                PluginPhase::Preparing,
                PluginPhase::Starting,
            ] {
                let text = progress_text(texts, "Weather", &progress(phase, 0, 0));
                assert!(text.contains(texts.get(phase_key(phase))), "{text}");
            }
        }
    }
}
