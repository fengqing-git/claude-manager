//! Conversations the daemon starts itself for a team's 監工 (`crate::lead`,
//! `docs/role-teams.md`〈怎麼開始〉): each in a host of its own, made for the run and removed
//! when it ends, which no account's lists show. Watching and commanding work as for any live
//! conversation; the daemon's own messages go in as a viewer of its own.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::{ChatAction, ChatCommand, ChatCommandResult, SendWhen};

use super::runners::RunnerConfig;
use super::service::{ChatService, Live};
use super::viewers::Viewer;
use crate::chat_host::team_owned;

/// How long ending a run waits for its programs before the host goes anyway.
const END_WAIT: Duration = Duration::from_secs(15);

/// A 監工 conversation to start.
pub(crate) struct TeamStart {
    pub(crate) instance: cm_model::InstanceId,
    /// The goal's folder, as the team names it.
    pub(crate) folder: String,
    pub(crate) team: String,
    pub(crate) goal: String,
    pub(crate) config: RunnerConfig,
}

impl ChatService {
    /// Starts a 監工 conversation in a new host of its own.
    pub(crate) async fn start_for_team(
        self: &Arc<Self>,
        start: TeamStart,
    ) -> Result<Arc<Live>, ApiError> {
        let cwd = self
            .surroundings
            .archive
            .start_folder(start.instance, &start.folder)
            .await?;
        let made = self
            .surroundings
            .hosts
            .create(
                start.instance,
                cwd,
                team_owned::record(&start.team, &start.goal),
                cm_proto::VERSION.to_owned(),
            )
            .await?;
        let host = self
            .surroundings
            .hosts
            .get(&made.id, |account| (self.surroundings.accounts)(account))
            .await?;
        let mut config = start.config;
        config.recovery = self.recovery();
        let runner = match self.starter().start(Arc::clone(&host), config) {
            Ok(runner) => runner,
            Err(error) => {
                self.surroundings.hosts.remove(&host).await;
                return Err(error);
            }
        };
        let live = Arc::new(Live::new(runner, host, false));
        self.add(Arc::clone(&live));
        super::monitor::spawn(self, &live);
        tracing::info!(host = %live.host.id, instance = %start.instance, goal = start.goal, "started a team's main conversation");
        Ok(live)
    }

    /// Sends `text` into `live` as the daemon, once the conversation can take it.
    pub(crate) async fn send_as_daemon(
        &self,
        live: &Live,
        key: String,
        text: String,
    ) -> Result<ChatCommandResult, ApiError> {
        let command = ChatCommand {
            chat: live.chat(),
            key,
            action: ChatAction::Send {
                text,
                images: Vec::new(),
                when: SendWhen::Queue,
            },
            viewer: None,
        };
        self.command(&Viewer::daemon(), command).await
    }

    /// Ends a 監工 conversation and removes its host; its record stays for the next one.
    pub(crate) async fn end_for_team(&self, live: &Live) {
        live.runner.close().await;
        if tokio::time::timeout(END_WAIT, live.runner.finished())
            .await
            .is_err()
        {
            tracing::warn!(host = %live.host.id, "a team's main conversation took long to end; its host goes anyway");
        }
        self.surroundings.hosts.remove(&live.host).await;
    }
}
