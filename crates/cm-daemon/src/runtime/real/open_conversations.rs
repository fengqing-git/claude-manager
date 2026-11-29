//! The conversations Claude Code has open inside an account's Linux, those it keeps on its own
//! disk, its conversation view, and ending or removing one conversation there; also the output
//! of a program the daemon runs there for itself.

use cm_instance::{InstanceError, RemovedConversationFiles, StoppedConversation};
use cm_proto::ApiError;

use super::{RealAccount, mapping};

impl RealAccount {
    /// What `argv` prints on stdout in Linux from the daemon's own session: at most `limit`
    /// bytes, within `time`.
    pub(crate) async fn service_output(
        &self,
        argv: Vec<String>,
        limit: usize,
        time: std::time::Duration,
    ) -> Result<Vec<u8>, String> {
        let run = async {
            let mut session = self
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| error.to_string())?;
            let mut output = Vec::new();
            while let Some(event) = session.recv().await {
                match event {
                    cm_instance::SessionEvent::Stdout(bytes) => {
                        let room = limit.saturating_sub(output.len());
                        output.extend_from_slice(&bytes[..bytes.len().min(room)]);
                    }
                    cm_instance::SessionEvent::Exit(_) => break,
                    _ => {}
                }
            }
            Ok(output)
        };
        tokio::time::timeout(time, run)
            .await
            .map_err(|_| "it took too long".to_owned())?
    }

    /// Empty when Linux does not run or cannot be asked.
    pub(crate) async fn open_conversations(&self) -> Vec<cm_conversations::Registered> {
        self.runtime.open_conversations().await.unwrap_or_default()
    }

    /// Empty when Linux does not run: nothing can hold a conversation there. An error when it
    /// runs and could not say.
    pub(crate) async fn checked_open_conversations(
        &self,
    ) -> Result<Vec<cm_conversations::Registered>, ApiError> {
        match self.runtime.open_conversations().await {
            Ok(open) => Ok(open),
            Err(InstanceError::NotRunning) => Ok(Vec::new()),
            Err(error) => Err(mapping::instance_error(error, &self.command)),
        }
    }

    pub(crate) async fn list_conversations(
        &self,
        known: &[cm_instance::KnownTranscript],
    ) -> Result<cm_instance::TranscriptListing, ApiError> {
        self.runtime
            .list_conversations(known)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command))
    }

    pub(crate) async fn find_delegations(
        &self,
        jobs: &[String],
        since_ms: i64,
    ) -> Result<cm_instance::DelegationSearch, ApiError> {
        self.runtime
            .find_delegations(jobs, since_ms)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command))
    }

    /// `None` when Linux does not run.
    pub(crate) async fn conversation_status(&self) -> Option<cm_instance::ConversationStatus> {
        self.runtime.conversation_status().await
    }

    /// `None` when Linux does not run; asks it nothing.
    pub(crate) fn conversation_mount(&self) -> Option<cm_instance::ConversationMount> {
        self.runtime.conversation_mount()
    }

    pub(crate) async fn stop_conversation(
        &self,
        session: &str,
    ) -> Result<StoppedConversation, ApiError> {
        self.runtime
            .stop_conversation(session)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command))
    }

    pub(crate) async fn remove_conversation_files(
        &self,
        session: &str,
    ) -> Result<RemovedConversationFiles, ApiError> {
        self.runtime
            .remove_conversation_files(session)
            .await
            .map_err(|error| mapping::instance_error(error, &self.command))
    }
}
