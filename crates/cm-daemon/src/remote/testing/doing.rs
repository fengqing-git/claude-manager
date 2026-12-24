//! What the scripted chat service does for a phone of the second contract version (P2): it
//! records every setting, stop, branch, end and question about worktrees that reached it,
//! answers as a test set it to, and can hold one kind of call until the test lets it go.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_chat_proto::desktop::DesktopAction;
use cm_chat_proto::{ChatRef, PermissionModeId, StartChat};
use cm_proto::ApiError;
use tokio::sync::Notify;

use crate::remote::api::{
    BranchWay, Branched, BranchedDraft, BridgeMessage, ChatQuestion, ModeFor, PhoneBranch,
    WorktreeLaunch,
};

/// The conversation a branch goes on as.
pub(crate) fn branched_chat() -> ChatRef {
    ChatRef {
        instance: super::chats::account(),
        session: "44444444-2222-4333-8444-555555555555".to_owned(),
    }
}

#[derive(Default)]
struct State {
    controls: Vec<(String, DesktopAction)>,
    files: Vec<String>,
    ended: Vec<ChatRef>,
    branches: Vec<(BranchWay, Option<String>)>,
    worktree_starts: Vec<(StartChat, WorktreeLaunch)>,
    folders: Vec<String>,
    asked: Vec<ChatQuestion>,
    /// What the bridge answers each question, in order.
    bridge: VecDeque<BridgeMessage>,
    /// What the next call of each kind answers instead.
    refusals: Vec<(&'static str, ApiError)>,
    held: Vec<(&'static str, Arc<Notify>)>,
}

#[derive(Default)]
pub(crate) struct Doing {
    state: Mutex<State>,
}

impl Doing {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next call of `kind` waits until the test notifies what this gives.
    pub(crate) fn hold(&self, kind: &'static str) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        self.state().held.push((kind, Arc::clone(&notify)));
        notify
    }

    /// The next call of `kind` answers `refusal`.
    pub(crate) fn refuse(&self, kind: &'static str, refusal: ApiError) {
        self.state().refusals.push((kind, refusal));
    }

    pub(crate) fn list_files(&self, files: &[&str]) {
        self.state().files = files.iter().map(|file| (*file).to_owned()).collect();
    }

    /// The account's live conversations work in `folders`.
    pub(crate) fn run_in(&self, folders: &[&str]) {
        self.state().folders = folders.iter().map(|folder| (*folder).to_owned()).collect();
    }

    pub(crate) fn bridge_says(&self, answer: BridgeMessage) {
        self.state().bridge.push_back(answer);
    }

    pub(crate) fn controls(&self) -> Vec<(String, DesktopAction)> {
        self.state().controls.clone()
    }

    pub(crate) fn ended(&self) -> Vec<ChatRef> {
        self.state().ended.clone()
    }

    pub(crate) fn branches(&self) -> Vec<(BranchWay, Option<String>)> {
        self.state().branches.clone()
    }

    pub(crate) fn worktree_starts(&self) -> Vec<(StartChat, WorktreeLaunch)> {
        self.state().worktree_starts.clone()
    }

    pub(crate) fn asked(&self) -> Vec<ChatQuestion> {
        self.state().asked.clone()
    }

    async fn turn(&self, kind: &'static str) -> Result<(), ApiError> {
        let held = {
            let mut state = self.state();
            let at = state.held.iter().position(|(held, _)| *held == kind);
            at.map(|at| state.held.remove(at).1)
        };
        if let Some(notify) = held {
            notify.notified().await;
        }
        let mut state = self.state();
        match state
            .refusals
            .iter()
            .position(|(refused, _)| *refused == kind)
        {
            Some(at) => Err(state.refusals.remove(at).1),
            None => Ok(()),
        }
    }

    pub(crate) async fn control(&self, key: String, action: DesktopAction) -> Result<(), ApiError> {
        self.turn("control").await?;
        self.state().controls.push((key, action));
        Ok(())
    }

    pub(crate) async fn files(&self) -> Result<Vec<String>, ApiError> {
        self.turn("files").await?;
        Ok(self.state().files.clone())
    }

    pub(crate) async fn end(&self, chat: &ChatRef) -> Result<(), ApiError> {
        self.turn("end").await?;
        self.state().ended.push(chat.clone());
        Ok(())
    }

    /// As the service: the new conversation in the mode `mode_for` gives for `plan`, the one
    /// the copied conversation ran in; from a message, it comes back as the draft.
    pub(crate) async fn branch(
        &self,
        branch: PhoneBranch,
        mode_for: ModeFor,
    ) -> Result<Branched, ApiError> {
        self.turn("branch").await?;
        let is_from_message = branch.from.as_deref() == Some("u1");
        self.state().branches.push((branch.way, branch.from));
        let last = Some(PermissionModeId::Plan);
        Ok(Branched {
            chat: branched_chat(),
            mode: mode_for(last),
            last,
            draft: is_from_message.then(|| BranchedDraft {
                text: "fix the login page".to_owned(),
                images: Vec::new(),
            }),
            left: None,
        })
    }

    pub(crate) fn start_in_worktree(&self, start: StartChat, worktree: WorktreeLaunch) {
        self.state().worktree_starts.push((start, worktree));
    }

    pub(crate) fn live_folders(&self) -> Vec<String> {
        self.state().folders.clone()
    }

    pub(crate) async fn ask_in_folder(
        &self,
        folder: &str,
        question: ChatQuestion,
    ) -> Option<Result<BridgeMessage, ApiError>> {
        if !self.state().folders.iter().any(|runs| runs == folder) {
            return None;
        }
        if let Err(refusal) = self.turn("ask").await {
            return Some(Err(refusal));
        }
        let mut state = self.state();
        state.asked.push(question);
        let answer = state.bridge.pop_front()?;
        Some(Ok(answer))
    }
}
