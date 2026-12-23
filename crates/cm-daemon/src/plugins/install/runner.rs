//! The installer's plugins run in the daemon's own place for them, `crate::plugins::Plugins`; this
//! is the installer's view of it.

use std::sync::Arc;

use async_trait::async_trait;
use cm_plugin_channel::LogLevel;
use cm_plugin_channel::exports::AttachKind;
use cm_proto::{PluginGrantEnd, PluginKind, PluginLogLevel, PluginLogLine, PublisherTier};
use tokio::sync::watch;

use super::ports::{Launch, Program, RunState, RunStatus, Runner};
use crate::plugins::{self, Grant, LogEntry, PluginSpec, PluginState, PluginStatus, Plugins, Tier};

/// Plugins as the daemon runs them.
pub(crate) struct Processes(pub(crate) Arc<Plugins>);

#[async_trait]
impl Runner for Processes {
    async fn start(&self, launch: Launch) -> Result<(), String> {
        let spec = spec(launch)?;
        self.0.start(spec).await.map_err(|error| error.to_string())
    }

    async fn stop(&self, id: &str, why: PluginGrantEnd) {
        self.0.stop(id, why).await;
    }

    fn sign_out(&self) {
        self.0.grants().sign_out();
    }

    fn status(&self, id: &str) -> Option<RunStatus> {
        self.0.status(id).as_ref().map(run_status)
    }

    fn watch(&self, id: &str) -> Option<watch::Receiver<RunStatus>> {
        let mut source = self.0.watch(id)?;
        let (sender, receiver) = watch::channel(run_status(&source.borrow_and_update()));
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = source.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        sender.send_replace(run_status(&source.borrow_and_update()));
                    }
                    () = sender.closed() => return,
                }
            }
        });
        Some(receiver)
    }

    fn hosts_session(&self, id: &str) -> bool {
        self.0.grants().hosts(id)
    }

    fn session_changes(&self) -> watch::Receiver<u64> {
        self.0.grants().changes()
    }

    fn has_busy_conversation(&self, id: &str) -> bool {
        self.0.has_busy_conversation(id)
    }

    fn log(&self, id: &str, lines: usize) -> Vec<PluginLogLine> {
        self.0.log(id, lines).into_iter().map(log_line).collect()
    }
}

/// What runs, granted what its signed document names.
fn spec(launch: Launch) -> Result<PluginSpec, String> {
    let kind = match launch.kind {
        PluginKind::App => AttachKind::App,
        PluginKind::Account => AttachKind::Account,
    };
    let tier = match launch.tier {
        PublisherTier::Regular => Tier::Regular,
        PublisherTier::Partner => Tier::Partner,
        PublisherTier::Official => Tier::Official,
    };
    let grant = Grant::new(
        kind,
        tier,
        &launch.permissions,
        &launch.domains,
        launch.accounts,
    )
    .map_err(|error| error.to_string())?;
    let program = match launch.program {
        Program::Wasm { component } => plugins::Program::Wasm { component },
        Program::Native { executable, signed } => plugins::Program::Native { executable, signed },
    };
    Ok(PluginSpec {
        id: launch.id,
        slug: launch.slug,
        name: launch.name,
        names: launch.names,
        version: launch.version,
        program,
        grant,
        data: launch.data,
        pages: launch.pages,
        floating: launch.floating,
        account_text: launch.account_text,
    })
}

fn run_status(status: &PluginStatus) -> RunStatus {
    let state = match &status.state {
        PluginState::Starting => RunState::Starting,
        PluginState::Running { .. } => RunState::Running,
        PluginState::Waiting { .. } => RunState::Waiting,
        PluginState::Failed { reason } => RunState::Failed(reason.clone()),
        PluginState::Stopped => RunState::Stopped,
    };
    RunStatus {
        state,
        failures: status.failures,
    }
}

fn log_line(entry: LogEntry) -> PluginLogLine {
    let level = match entry.level {
        LogLevel::Debug => PluginLogLevel::Debug,
        LogLevel::Info => PluginLogLevel::Info,
        LogLevel::Warn => PluginLogLevel::Warn,
        LogLevel::Error => PluginLogLevel::Error,
    };
    PluginLogLine {
        at: entry.at,
        level,
        message: entry.message,
    }
}

#[cfg(test)]
#[path = "running_tests.rs"]
mod running_tests;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cm_model::InstanceId;
    use cm_proto::plugin_api::Scope;
    use jiff::Timestamp;

    use super::*;
    use crate::plugins::grant::Service;

    fn launch(accounts: Vec<InstanceId>) -> Launch {
        Launch {
            id: "6f1c2d3e-0000-4000-8000-000000000001".to_owned(),
            slug: "weather-helper".to_owned(),
            name: "Weather helper".to_owned(),
            names: Default::default(),
            version: "1.2.0".to_owned(),
            program: Program::Wasm {
                component: PathBuf::from("plugins/a/1.2.0+3/.cm-component.cwasm"),
            },
            kind: PluginKind::Account,
            tier: PublisherTier::Partner,
            permissions: vec![
                "chat.read".to_owned(),
                "network".to_owned(),
                "storage".to_owned(),
            ],
            domains: vec!["api.example.com".to_owned()],
            accounts,
            data: PathBuf::from("plugins/a/data"),
            pages: vec!["main".to_owned()],
            floating: Vec::new(),
            account_text: None,
        }
    }

    #[test]
    fn gives_the_accounts_the_text_it_was_launched_with() {
        let text = std::sync::Arc::new(crate::plugins::account::testing::account_text(
            "weather-helper",
            &[("commands/coach.md", "Coach.\n")],
        ));
        let mut launched = launch(vec![InstanceId::generate()]);
        launched.account_text = Some(std::sync::Arc::clone(&text));
        assert_eq!(spec(launched).expect("granted").account_text, Some(text));
    }

    #[test]
    fn runs_with_what_the_signed_document_grants() {
        let account = InstanceId::generate();
        let spec = spec(launch(vec![account])).expect("granted");
        assert_eq!(
            (spec.id.as_str(), spec.slug.as_str(), spec.name.as_str()),
            (
                "6f1c2d3e-0000-4000-8000-000000000001",
                "weather-helper",
                "Weather helper"
            )
        );
        assert_eq!(spec.version, "1.2.0");
        let component = PathBuf::from("plugins/a/1.2.0+3/.cm-component.cwasm");
        assert_eq!(spec.program, plugins::Program::Wasm { component });
        assert_eq!(
            (spec.data, spec.pages),
            (PathBuf::from("plugins/a/data"), vec!["main".to_owned()])
        );
        let grant = spec.grant;
        assert_eq!(
            (grant.kind(), grant.tier()),
            (AttachKind::Account, Tier::Partner)
        );
        assert!(grant.has_scope(Scope::ChatRead) && !grant.has_scope(Scope::ChatSend));
        assert!(
            grant.has(Service::Network) && grant.has(Service::Storage) && !grant.has(Service::Ui)
        );
        assert!(grant.declares("api.example.com") && !grant.declares("example.com"));
        assert!(grant.may_act_for(account) && !grant.may_act_for(InstanceId::generate()));

        let mut unknown = launch(vec![account]);
        unknown.permissions.push("mind.read".to_owned());
        assert!(
            super::spec(unknown).is_err(),
            "names it does not know are refused"
        );
    }

    #[test]
    fn shows_how_the_process_is_doing() {
        let status = |state| PluginStatus {
            id: "a".to_owned(),
            slug: "weather-helper".to_owned(),
            version: "1.2.0".to_owned(),
            state,
            failures: 2,
            running_since: None,
        };
        let seen = |state| run_status(&status(state));
        let reason = "exit status 4".to_owned();
        assert_eq!(seen(PluginState::Starting).state, RunState::Starting);
        assert_eq!(
            seen(PluginState::Running { pid: Some(7) }).state,
            RunState::Running
        );
        let waiting = PluginState::Waiting {
            reason: reason.clone(),
            retry_at: Timestamp::UNIX_EPOCH,
        };
        assert_eq!(
            seen(waiting),
            RunStatus {
                state: RunState::Waiting,
                failures: 2
            }
        );
        let failed = seen(PluginState::Failed {
            reason: reason.clone(),
        });
        assert_eq!(failed.state, RunState::Failed(reason));
        assert_eq!(seen(PluginState::Stopped).state, RunState::Stopped);
    }

    #[test]
    fn log_lines_keep_their_time_and_level() {
        let at = Timestamp::UNIX_EPOCH;
        let line = log_line(LogEntry {
            at,
            level: LogLevel::Warn,
            message: "slow".to_owned(),
        });
        assert_eq!(
            line,
            PluginLogLine {
                at,
                level: PluginLogLevel::Warn,
                message: "slow".to_owned()
            }
        );
    }
}
