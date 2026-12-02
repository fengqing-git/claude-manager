//! Code Mode for a member's conversation, by the leads' rules (`crew::lead::code_mode`): Claude
//! Code resumes one that was started in it only with it on. What a conversation was started with
//! is not kept here: it starts the account's way, and once Claude Code refuses, the other way
//! round from its next try on.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use cm_model::InstanceId;

use crate::crew::lead::code_mode::CodeMode;

const MAX_KEPT: usize = 1024;

/// By task and account, whether it starts with Code Mode on whatever the account's option says.
#[derive(Debug, Default)]
pub(in crate::crew::engine) struct CodeModes(Mutex<HashMap<(String, InstanceId), bool>>);

impl CodeModes {
    pub(super) fn of(&self, task: &str, account: InstanceId, is_option: bool) -> CodeMode {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_on = kept.get(&(task.to_owned(), account)).copied();
        CodeMode::of(is_on, is_option)
    }

    /// Claude Code refused it as `tried`, or asks whether to turn it on: the other way next time.
    pub(super) fn refused(&self, task: &str, account: InstanceId, tried: CodeMode) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.insert((task.to_owned(), account), !tried.is_on);
    }
}
