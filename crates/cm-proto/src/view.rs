//! Entities as clients see them: stored configuration joined with runtime state.

use cm_model::{FolderId, Instance, InstanceId, Preferences, Profile, Proxy};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::components::ComponentInfo;
use crate::login::LoginRequest;
use crate::status::InstanceStatus;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceView {
    pub instance: Instance,
    pub status: InstanceStatus,
    /// The company manages the account's proxy: its address and exit IP are never shown,
    /// `instance.proxyId` names a proxy missing from the proxy list, and changing it fails
    /// with `proxy_managed`. A company-managed account may have no proxy yet
    /// (`instance.proxyId` null).
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub proxy_hidden: bool,
    /// The account's Linux was signed in to a seat on the monitoring list, so the company
    /// manages its proxy for good and may replace it remotely.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub managed: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub id: FolderId,
    pub path: String,
    /// Accounts that may see this folder. Each may change it too, unless it is in `readOnly`.
    pub instances: Vec<InstanceId>,
    /// The accounts of `instances` that only read the folder.
    #[serde(default)]
    pub read_only: Vec<InstanceId>,
    pub state: FolderState,
    pub created_at: Timestamp,
    /// The account whose own folder this is ("This computer", see `folder.workspace`);
    /// absent for folders the user shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub workspace_of: Option<InstanceId>,
    /// The accounts of `instances` whose access a collaboration task gave or widened, with the
    /// task (`docs/delegation.md`〈自動共用資料夾〉); absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<FolderTaskShare>>"))]
    pub shared_for_tasks: Vec<FolderTaskShare>,
    /// More about a folder that is not `ok`, when the daemon knows more than `state` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub issue: Option<FolderIssue>,
}

/// Why a shared folder is `missing` or `inaccessible`, and for how long.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FolderIssue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<FolderCause>,
    /// What the system said when it would not open the folder, for 「詳細資訊」.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub os_error: Option<OsError>,
    /// While the daemon, which looks at the shared folders every few seconds, keeps finding the
    /// folder `missing` or `inaccessible`: when it first did. Gone once the folder can be used
    /// again; the accounts that see it then get it back by themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub unreachable_since: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FolderCause {
    /// macOS refused Claude Manager's background service whatever the folder's permissions say
    /// (`EPERM`), as a privacy setting, security software or a passing refusal does.
    Refused,
    /// The folder's own permissions keep the user out (`EACCES`; on Windows, access denied).
    NoPermission,
    /// The disk the folder is on is not connected.
    DiskMissing,
}

/// A system error as 「詳細資訊」 shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OsError {
    /// As the system names it, such as `EPERM`.
    pub code: String,
    /// The system's own words.
    pub message: String,
}

/// An account's access to a folder as a collaboration task left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FolderTaskShare {
    pub instance: InstanceId,
    pub change: FolderTaskChange,
    /// The account of the goal's lead when an account leads it, else the account itself.
    pub leader: InstanceId,
    /// The task's id, and its title as it was when it changed the access. Empty for an old
    /// share that kept only the task's number.
    pub job: String,
    pub label: String,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FolderTaskChange {
    /// The task let the account see and change the folder.
    Shared,
    /// The task let an account that only read the folder change it.
    MadeWritable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FolderState {
    Ok,
    /// Nothing exists at the path any more.
    Missing,
    /// A different folder now sits at the path; it must be shared again.
    Changed,
    /// The folder could not be checked, for example because macOS denied access; `issue` says
    /// why when the daemon can tell.
    Inaccessible,
}

/// Result of `folder.check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FolderCheck {
    /// The shared folder containing the path, if any.
    pub folder: Option<FolderView>,
    pub is_shared: bool,
    /// The folder to offer sharing when the path is not shared: its git repository root, or
    /// the path itself. Absent when that folder may not be shared at all.
    pub suggestion: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RuntimeKind {
    /// No way to run accounts on this build.
    #[default]
    None,
    /// Simulated accounts for development and tests.
    Fake,
    /// Linux VMs on QEMU.
    Real,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub daemon_version: String,
    pub protocol: u32,
    pub pid: u32,
    pub profile: Profile,
    pub runtime: RuntimeKind,
    pub started_at: Timestamp,
    /// The previous daemon stopped without shutting down cleanly.
    pub recovered_from_crash: bool,
    pub instances: u32,
    pub running: u32,
    pub sessions: u32,
    pub data_dir: String,
    pub log_dir: String,
}

/// Everything a client needs to render; sent first after subscribing to events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub system: SystemStatus,
    pub instances: Vec<InstanceView>,
    pub proxies: Vec<Proxy>,
    pub folders: Vec<FolderView>,
    pub preferences: Preferences,
    #[serde(default)]
    pub components: Vec<ComponentInfo>,
    /// Sign-in pages waiting to be shown, oldest first.
    #[serde(default)]
    pub logins: Vec<LoginRequest>,
    /// Always empty: no browser of an account runs on this computer.
    #[serde(default)]
    pub browsers: Vec<crate::BrowserStatus>,
    /// Authorizations under way, and those that just ended (`engine.authorization`).
    #[serde(default)]
    pub authorizations: Vec<crate::EngineAuthorization>,
    /// What waits for an answer about sign-ins of the accounts' Claude Desktop (`engine.offer`).
    #[serde(default)]
    pub engine_offers: Vec<crate::EngineOffer>,
    /// Desktop apps wanted on screen that nothing has opened yet (`desktop.wanted`).
    #[serde(default)]
    pub desktop_wanted: Vec<crate::DesktopWanted>,
    /// Whether the accounts' browser is Google Chrome in their Linux: always; daemons that leave
    /// it out mean `false`.
    #[serde(default)]
    pub guest_browser: bool,
}
