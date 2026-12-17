//! `cm components`: the downloads accounts need.

use std::io::IsTerminal;
use std::time::Duration;

use crate::signals::{SignalKind, signal};
use cm_client::Client;
use cm_proto::method;
use cm_proto::{
    ComponentId, ComponentInfo, ComponentState, ComponentTarget, Event, InstallComponent,
};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};

use crate::app::{App, Failure};
use crate::cli::{ComponentName, ComponentsCommand};
use crate::i18n::Texts;
use crate::labels;
use crate::output::{Table, print_json};
use crate::units::format_mebibytes;

const TICK: Duration = Duration::from_millis(100);
/// The exit status after Ctrl-C, as shells report a SIGINT.
const INTERRUPTED: i32 = 130;

pub(crate) async fn run(app: &mut App, command: ComponentsCommand) -> Result<i32, Failure> {
    match command {
        ComponentsCommand::List { json } => list(app, json).await,
        ComponentsCommand::Install { component } => install(app, component).await,
        ComponentsCommand::Remove { component } => {
            let removed = app
                .call::<method::ComponentsRemove>(ComponentTarget { id: id(component) })
                .await?;
            let texts = app.texts();
            let name = labels::component(texts, removed.id);
            println!("{}", texts.format("component.removed", &[("name", &name)]));
            Ok(0)
        }
    }
}

fn id(component: ComponentName) -> ComponentId {
    match component {
        ComponentName::Linux => ComponentId::Linux,
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let components = app.call::<method::ComponentsList>(()).await?;
    if json {
        print_json(&components)?;
        return Ok(0);
    }
    let texts = app.texts();
    let headers = [
        "component.name",
        "component.status",
        "component.version",
        "component.size",
    ]
    .iter()
    .map(|key| texts.get(key).to_owned())
    .collect();
    let mut table = Table::new(headers);
    for component in &components {
        table.push(vec![
            labels::component(texts, component.id).to_owned(),
            labels::component_state(texts, &component.state),
            component.version.clone().unwrap_or_else(|| "—".to_owned()),
            component
                .size_mib
                .map_or_else(|| "—".to_owned(), format_mebibytes),
        ]);
    }
    anstream::print!("{}", table.render());
    Ok(0)
}

/// Installs and shows progress until done. Ctrl-C stops the download, which the next
/// install resumes; once the download is complete, unpacking finishes in the background.
async fn install(app: &mut App, component: ComponentName) -> Result<i32, Failure> {
    let request = InstallComponent { id: id(component) };
    // Connecting first switches to the language the user picked.
    app.client().await?;
    let texts = app.texts();
    let client = app.client().await?;
    let started = client.call::<method::ComponentsInstall>(request).await?;
    follow(client, texts, started).await
}

/// Shows progress until the install under way ends.
async fn follow(client: &Client, texts: Texts, started: ComponentInfo) -> Result<i32, Failure> {
    let id = started.id;
    let mut interrupt =
        signal(SignalKind::Interrupt).map_err(|error| Failure::Message(error.to_string()))?;
    // The snapshot that opens the subscription covers changes since the install started.
    let mut events = client.subscribe(None).await?;
    let progress = Progress::new(texts);
    progress.show(&started);
    let mut current = started;
    while current.state.is_busy() {
        tokio::select! {
            event = events.next_event() => {
                let info = match event {
                    Some(Event::ComponentChanged(info)) => Some(info),
                    Some(Event::Snapshot(snapshot)) => snapshot.components.into_iter().find(|info| info.id == id),
                    Some(_) => None,
                    None => return Err(cm_proto::ApiError::disconnected().into()),
                };
                if let Some(info) = info.filter(|info| info.id == id) {
                    progress.show(&info);
                    current = info;
                }
            }
            _ = interrupt.recv() => {
                progress.finish();
                let after = client
                    .call::<method::ComponentsCancel>(ComponentTarget { id })
                    .await?;
                // A finished download is unpacked regardless; only the download can stop.
                let key = if after.state.is_busy() {
                    "component.finishing"
                } else {
                    "component.cancelled"
                };
                eprintln!("{}", texts.get(key));
                return Ok(INTERRUPTED);
            }
        }
    }
    progress.finish();
    match current.state {
        ComponentState::Failed { error } => Err(error.into()),
        ComponentState::Installed => {
            println!("{}", installed(texts, &current));
            Ok(0)
        }
        // Someone cancelled it elsewhere.
        _ => {
            eprintln!("{}", texts.get("component.cancelled"));
            Ok(INTERRUPTED)
        }
    }
}

fn installed(texts: Texts, info: &ComponentInfo) -> String {
    let name = labels::component(texts, info.id);
    let version = info.version.clone().unwrap_or_default();
    texts.format(
        "component.installed",
        &[("name", &name), ("version", &version)],
    )
}

/// A spinner with the install's state on stderr, when stderr is a terminal.
struct Progress {
    bar: Option<ProgressBar>,
    texts: Texts,
}

impl Progress {
    fn new(texts: Texts) -> Self {
        let bar = std::io::stderr().is_terminal().then(|| {
            let bar = ProgressBar::with_draw_target(None, ProgressDrawTarget::stderr());
            bar.set_style(ProgressStyle::default_spinner());
            bar.enable_steady_tick(TICK);
            bar
        });
        Self { bar, texts }
    }

    fn show(&self, info: &ComponentInfo) {
        if let Some(bar) = &self.bar {
            let name = labels::component(self.texts, info.id);
            let state = labels::component_state(self.texts, &info.state);
            bar.set_message(format!("{name}: {state}"));
        }
    }

    fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.finish();
    }
}
