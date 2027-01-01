//! An account's Linux for tests that only ask about it, and this computer.
#![cfg(unix)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cm_model::InstanceId;
use cm_proto::{InstanceState, Program};
use futures::future::BoxFuture;

use super::linux::{FolderShare, Linux, LinuxCapacity, Process};
use super::scheduler::host::HostMemory;

/// This computer for tests: agents get a plain `PATH`, the home folder is `root/home`, and
/// programs are recorded in `root/pids`.
pub(crate) fn computer(root: &std::path::Path) -> Arc<super::Computer> {
    let (home, pids) = (root.join("home"), root.join("pids"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&pids).unwrap();
    super::Computer::fixed(
        vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), home.display().to_string()),
        ],
        pids,
        home,
        // A stand-in for `cm`: only its path ends up in an agent's arguments.
        Some(root.join("cm")),
    )
}

/// Accounts whose Linux runs, unless stopped; no program starts in them.
#[derive(Default)]
pub(crate) struct FakeLinux {
    /// Accounts whose Linux does not run.
    pub(crate) stopped: Mutex<Vec<InstanceId>>,
    /// Accounts that work with an API.
    pub(crate) paid_by_use: Mutex<Vec<InstanceId>>,
    /// What `claude -p /usage` prints in each account, and the accounts asked.
    pub(crate) usage: Mutex<HashMap<InstanceId, String>>,
    pub(crate) usage_asked: Mutex<Vec<InstanceId>>,
    /// What this computer's memory reads; unread unless set.
    pub(crate) host_memory: Mutex<Option<HostMemory>>,
}

impl FakeLinux {
    pub(crate) fn new() -> Arc<Self> {
        Arc::default()
    }

    fn is_stopped(&self, account: InstanceId) -> bool {
        self.stopped.lock().unwrap().contains(&account)
    }
}

impl Linux for FakeLinux {
    fn prepare(&self, _account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn open(
        &self,
        _account: InstanceId,
        _program: Program,
        _cwd: PathBuf,
        _env: Vec<(String, String)>,
        _origin: String,
        _tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        Box::pin(async { Err("no program runs here".to_owned()) })
    }

    fn state(&self, account: InstanceId) -> InstanceState {
        if self.is_stopped(account) {
            InstanceState::Stopped
        } else {
            InstanceState::Running
        }
    }

    fn is_sign_in_ended(&self, _account: InstanceId) -> bool {
        false
    }

    fn is_paid_by_use(&self, account: InstanceId) -> bool {
        self.paid_by_use.lock().unwrap().contains(&account)
    }

    fn mcp_connections(&self, _account: InstanceId) -> usize {
        0
    }

    fn recheck_sign_in(&self, _account: InstanceId) {}

    fn running_since(&self, account: InstanceId) -> Option<jiff::Timestamp> {
        (!self.is_stopped(account)).then_some(jiff::Timestamp::UNIX_EPOCH)
    }

    fn read_usage(&self, account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        self.usage_asked.lock().unwrap().push(account);
        let said = self.usage.lock().unwrap().get(&account).cloned();
        Box::pin(async move {
            said.map(String::into_bytes)
                .ok_or_else(|| "no usage here".to_owned())
        })
    }

    fn share_folder(&self, _share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn read_capacity(&self, _account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        Box::pin(async { None })
    }

    fn host_memory(&self) -> Option<HostMemory> {
        *self.host_memory.lock().unwrap()
    }
}
