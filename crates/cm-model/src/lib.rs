//! Domain types and validation. No I/O, apart from time zone names being checked
//! against jiff's time zone database.

mod backup;
mod browser_local_service;
mod build_place;
mod claude_version;
mod environment;
mod folder;
mod guest_path;
mod hardware;
pub mod heavy_command;
mod id;
mod instance;
mod instance_ref;
mod launch_options;
mod login_session;
mod name;
mod preferences;
mod profile;
mod proxy;
mod proxy_location;
pub mod redact;
mod shortcut;
mod validation;

pub use backup::BackupPassword;
pub use browser_local_service::BrowserLocalServiceTarget;
pub use build_place::BuildPlace;
pub use claude_version::{ClaudeVersion, ClaudeVersionError, LATEST_CLAUDE_VERSION};
pub use environment::{Environment, Locale, Timezone};
pub use folder::{Folder, FolderIdentity, LINUX_RESERVED_PATHS, MAX_FOLDERS, covered_linux_path};
#[cfg(windows)]
pub use guest_path::from_host as guest_path_from_host;
pub use guest_path::{guest_path, host_path, windows_host_path};
pub use hardware::{
    AcpiIdentity, ArmCpuModel, BiosIdentity, BoardIdentity, ChassisIdentity, CpuIdentity,
    CpuVendor, DiskIdentity, DiskModel, DisplayIdentity, GpuIdentity, GpuModel, HardwareArch,
    HardwareEdit, HardwareError, HardwarePresentation, HardwareProfile, HostIdentity, MemoryModule,
    NicIdentity, NicModel, PresetSummary, SystemIdentity, TpmIdentity, UsbControllerModel,
    UsbDevice, legacy_mac, preset_summaries,
};
pub use id::{BrowserKeyId, FolderId, InstanceId, LoginRequestId, ProxyId, SessionId, SshServerId};
pub use instance::{Color, Instance, InvalidSlot, MAX_TASK_LIMIT, Resources, Slot, is_task_limit};
pub use instance_ref::{InstanceRef, command_slot};
pub use launch_options::{
    MAX_LAUNCH_OPTIONS, NEW_ACCOUNT_LAUNCH_OPTIONS, is_launch_option_id, tidy_launch_options,
};
pub use login_session::LoginSession;
pub use name::{InstanceName, ProxyName};
pub use preferences::{
    Appearance, ChatEngine, ChatEngineChoice, ChatEnginePreference, ChatEngineReason,
    DEVELOPMENT_CHAT_ENGINE, Language, LanguagePreference, Preferences, QuitBehavior,
    RELEASE_CHAT_ENGINE, TerminalPreferences, WallpaperFit, WallpaperPreferences,
    chat_engine_build_default,
};
pub use profile::Profile;
pub use proxy::{Host, Proxy, ProxyCredentials, ProxyProtocol, authority};
pub use proxy_location::ProxyLocationOverride;
pub use shortcut::{ManagerName, ShortcutPreferences};
pub use validation::{
    BackupPasswordProblem, CredentialsProblem, HostProblem, NameProblem, ParseEnumError,
    ResourceField, ValidationError,
};
