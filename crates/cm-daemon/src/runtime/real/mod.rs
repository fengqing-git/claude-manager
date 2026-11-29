//! Accounts as real Linux VMs: one cm-instance runtime per account, sharing a hypervisor,
//! the base image cache, and the sleep detector.

mod boot;
mod build_guard;
mod desktop;
pub(crate) mod desktop_features;
mod environment;
mod follow;
mod helpers;
mod instructions;
mod local_ssh;
pub(crate) mod mapping;
mod mcp;
mod meters;
mod monitor;
mod open_conversations;
#[cfg(target_os = "macos")]
mod packages;
mod plugins;
mod ports;
mod session;
mod setup;
mod sharing;
mod upstream;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod windows_assets;

use std::sync::{Arc, Mutex, PoisonError};

use cm_instance::{
    DataPaths, Deps, DesktopAssets, HostAccount, HostClockWatch, InstanceRuntime, OfflinePackages,
    SignedInAccount, StopMode,
};
use cm_model::{Instance, InstanceId, SessionId};
#[cfg(target_os = "macos")]
use cm_platform::is_hypervisor_supported;
use cm_proto::{ApiError, BootPhase, ErrorCode, ProxyHealth};
use cm_vm::Hypervisor;
use tokio_util::sync::CancellationToken;

pub(crate) use self::follow::RuntimeUpdate;
use self::helpers::HelperRecords;
pub(crate) use self::sharing::{SharingHandle, SharingTarget, TargetFolder};
use self::upstream::Upstream;
use super::{NoRuntime, ProgressFn, ReportFn, Services, SessionIo, SessionRequest};
use crate::errors::Chain;

pub(crate) struct RealRuntime {
    services: Services,
    hypervisor: Arc<dyn Hypervisor>,
    data: DataPaths,
    host: HostAccount,
    /// One sleep detector for every account.
    clock: HostClockWatch,
    helpers: Option<Arc<HelperRecords>>,
    /// The Debian packages that ship with the app; without them setup downloads from Debian.
    packages: Option<OfflinePackages>,
    /// The display program Claude Desktop's windows come through; without it there is none.
    desktop: Option<DesktopAssets>,
}

impl RealRuntime {
    /// QEMU on Hypervisor.framework through the `cm-vmhelper` next to the daemon, or why (also
    /// logged) this Mac cannot run it.
    #[cfg(target_os = "macos")]
    pub(crate) fn with_virtualization(services: Services) -> Result<Self, NoRuntime> {
        match is_hypervisor_supported() {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!("this Mac does not support virtualization");
                return Err(NoRuntime::Hypervisor);
            }
            Err(error) => {
                tracing::error!(error = %Chain(&error), "cannot tell whether virtualization works");
                return Err(NoRuntime::Hypervisor);
            }
        }
        let Some(helper) = crate::doctor::find_helper() else {
            tracing::error!("the VM helper cm-vmhelper was not found");
            return Err(NoRuntime::Failed);
        };
        let hypervisor = match cm_vm::qemu::QemuHypervisor::with_helper(&helper) {
            Ok(hypervisor) => Arc::new(hypervisor),
            Err(error) => {
                tracing::error!(error = %Chain(&error), "the VM programs are incomplete");
                return Err(NoRuntime::Failed);
            }
        };
        let helpers = HelperRecords::new(services.children.clone(), &helper);
        let packages = packages::bundled();
        let desktop = desktop::bundled(&helper);
        Self::build(
            hypervisor,
            Some(Arc::new(helpers)),
            packages,
            desktop,
            services,
        )
    }

    /// QEMU on Windows Hypervisor Platform, from the signed runtime release, or why (also
    /// logged) this PC cannot run it.
    #[cfg(windows)]
    pub(crate) fn with_virtualization(services: Services) -> Result<Self, NoRuntime> {
        let status = cm_platform::hypervisor_status();
        if !status.is_ready() {
            match &status {
                cm_platform::HypervisorStatus::Unknown(error) => tracing::error!(
                    error = %Chain(error),
                    "cannot tell whether Windows Hypervisor Platform works"
                ),
                _ => tracing::error!(
                    reason = status.reason(),
                    "Windows Hypervisor Platform is unavailable"
                ),
            }
            return Err(NoRuntime::Hypervisor);
        }
        match windows::hypervisor() {
            Ok(windows::Signed {
                hypervisor,
                packages,
                desktop,
            }) => Self::build(hypervisor, None, packages, desktop, services),
            Err(error) => {
                let detail = Chain(&error).to_string();
                tracing::error!(
                    error = %detail,
                    "the signed Windows runtime failed verification"
                );
                Err(NoRuntime::Verification(detail))
            }
        }
    }

    /// Any hypervisor; tests use cm-instance's fake one.
    pub(crate) fn with_hypervisor(
        hypervisor: Arc<dyn Hypervisor>,
        services: Services,
    ) -> Result<Self, NoRuntime> {
        Self::build(hypervisor, None, None, None, services)
    }

    fn build(
        hypervisor: Arc<dyn Hypervisor>,
        helpers: Option<Arc<HelperRecords>>,
        packages: Option<OfflinePackages>,
        desktop: Option<DesktopAssets>,
        services: Services,
    ) -> Result<Self, NoRuntime> {
        let host = match HostAccount::current() {
            Ok(host) => host,
            Err(error) => {
                tracing::error!(error = %Chain(&error), "cannot look up this computer's user account");
                return Err(NoRuntime::Failed);
            }
        };
        let data = DataPaths {
            instances: services.paths.instances_dir(),
            conversations: services.paths.conversations_dir(),
            mac_conversations: services.home.join(".claude").join("projects"),
        };
        Ok(Self {
            services,
            hypervisor,
            data,
            host,
            clock: HostClockWatch::start(),
            helpers,
            packages,
            desktop,
        })
    }

    /// The runtime of one account. It reports what Linux does on its own through `report`.
    pub(crate) fn account(&self, instance: &Instance, report: ReportFn) -> Arc<RealAccount> {
        let deps = Deps {
            hypervisor: Arc::clone(&self.hypervisor),
            images: self.services.components.images(),
            paths: self.data.clone(),
            account: self.host.clone(),
            clock: Some(self.clock.clone()),
            packages: self.packages.clone(),
        };
        let spec = mapping::spec(instance, &self.services.protected_paths);
        let runtime = InstanceRuntime::new(spec, deps);
        let closing = CancellationToken::new();
        let report: Arc<ReportFn> = Arc::new(report);
        let account = Arc::new_cyclic(|account| RealAccount {
            id: instance.id,
            command: instance.slot.command(),
            sharing: SharingHandle::spawn(account.clone(), closing.clone()),
            runtime,
            services: self.services.clone(),
            upstream: Upstream::new(),
            report: Arc::clone(&report),
            signed_in: Mutex::new(None),
            mcp: crate::mcp::AccountBridge::new(instance.id),
            desktop: self.desktop.clone(),
            closing,
        });
        follow::spawn(
            &account.runtime,
            account.command.clone(),
            report,
            self.helpers.clone(),
            account.closing.clone(),
        );
        mcp::spawn(&account);
        account.set_idle_minutes(0);
        account
    }
}

pub(crate) struct RealAccount {
    id: InstanceId,
    /// `claudeN`, which names the account in errors.
    command: String,
    runtime: InstanceRuntime,
    services: Services,
    /// The proxy the account's gateway forwards through.
    upstream: Upstream,
    sharing: SharingHandle,
    report: Arc<ReportFn>,
    /// Who Claude Code was last read to be signed in as, with its plan; only monitoring
    /// reads the plan (for listed seats), nothing shows or logs it.
    signed_in: Mutex<Option<SignedInAccount>>,
    /// The account's side of the MCP bridge, kept across hub restarts.
    mcp: Arc<crate::mcp::AccountBridge>,
    /// Claude Desktop's display program, as the app ships it.
    desktop: Option<DesktopAssets>,
    /// Ends the tasks that follow this account.
    closing: CancellationToken,
}

impl Drop for RealAccount {
    fn drop(&mut self) {
        self.closing.cancel();
    }
}

impl RealAccount {
    pub(crate) async fn export_disk_without_sessions(
        &self,
        workspace: std::path::PathBuf,
        cancel: &CancellationToken,
        progress: Option<cm_instance::ExportProgress>,
        gate: cm_instance::ExportGate<'_>,
    ) -> Result<cm_instance::ExportedDisk, ApiError> {
        match self
            .runtime
            .export_disk_without_sessions(workspace.clone(), cancel, progress, gate)
            .await
        {
            Ok(exported) => Ok(exported),
            Err(error) => {
                let space = tokio::task::spawn_blocking(move || {
                    cm_platform::volume_info(&workspace).map(|volume| volume.available_bytes)
                })
                .await
                .ok()
                .and_then(Result::ok);
                Err(mapping::export_error(&error, cancel.is_cancelled(), space))
            }
        }
    }

    pub(crate) async fn boot(
        self: &Arc<Self>,
        instance: &Instance,
        progress: &ProgressFn,
        cancel: &CancellationToken,
    ) -> Result<super::Machine, ApiError> {
        boot::run(self, instance, progress, cancel).await?;
        Ok(super::Machine::Real)
    }

    /// Stops Linux gracefully, Claude Desktop's sessions first; `force` cuts the graceful
    /// part short.
    pub(crate) async fn stop(&self, force: &CancellationToken) {
        // Forced from the start: a graceful stop begun beside it could still miss being cut
        // short and wait for Claude Desktop and the poweroff.
        let result = if force.is_cancelled() {
            self.runtime.stop(StopMode::Force).await
        } else {
            let graceful = self.runtime.stop(StopMode::Graceful);
            tokio::pin!(graceful);
            tokio::select! {
                result = &mut graceful => result,
                () = force.cancelled() => {
                    let (graceful, forced) = tokio::join!(graceful, self.runtime.stop(StopMode::Force));
                    graceful.and(forced)
                }
            }
        };
        if let Err(error) = result {
            tracing::warn!(instance = %self.id, error = %Chain(&error), "stopping Linux failed");
        }
    }

    /// What a graceful stop needs on top of the usual budget now.
    pub(crate) fn extra_stop_time(&self) -> std::time::Duration {
        self.runtime.extra_stop_time()
    }

    pub(crate) fn open_session(
        self: &Arc<Self>,
        instance: &Instance,
        id: SessionId,
        request: &SessionRequest,
    ) -> Result<SessionIo, ApiError> {
        if !self.runtime.state().borrow().is_ready() {
            return Err(
                ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
                    .with_param("account", &self.command),
            );
        }
        Ok(session::spawn(self, instance, id, request))
    }

    /// Waiting for the base image when there is none; an account whose disk exists already
    /// moves on to the proxy at once.
    pub(crate) fn first_phase(&self) -> BootPhase {
        if self.services.components.has_linux() {
            BootPhase::CheckingProxy
        } else {
            BootPhase::WaitingForDownload
        }
    }

    pub(crate) fn set_idle_minutes(&self, minutes: u32) {
        let limit = (minutes > 0).then(|| self.services.idle_unit * minutes);
        self.runtime.set_idle_limit(limit);
    }

    pub(crate) fn config_changed(&self, instance: &Instance) {
        self.runtime
            .set_resources(mapping::resources(&instance.resources));
        self.runtime.set_hardware(&instance.hardware);
        self.runtime.set_claude_version(instance.claude_version);
    }

    /// The running Linux holds Claude Code to another release than `instance` asks for; a boot
    /// that has yet to take the setting takes the new one.
    pub(crate) fn claude_version_waits(&self, instance: &Instance) -> bool {
        self.runtime
            .claude_version_taken()
            .is_some_and(|taken| taken != instance.claude_version)
    }

    /// Applies at once to the account's gateway, whether or not Linux runs.
    pub(crate) fn set_lan_access(&self, enabled: bool) {
        let was_enabled = self.runtime.net().lan_access();
        self.runtime.set_lan_access(enabled);
        if was_enabled != enabled {
            tracing::info!(instance = %self.id, lan_access = enabled, "changed the account's LAN access");
        }
    }

    /// Applies at once to a running Linux; a stopped one reads it at its next start.
    pub(crate) fn set_build_place(&self, place: cm_model::BuildPlace) {
        self.runtime.set_build_place(place);
        tracing::info!(instance = %self.id, %place, "changed where the account builds");
    }

    pub(crate) fn sharing(&self) -> &SharingHandle {
        &self.sharing
    }

    pub(crate) fn hold(&self) -> cm_instance::ActivityGuard {
        self.runtime.hold()
    }

    pub(crate) fn net(&self) -> Arc<cm_instance::NetStack> {
        self.runtime.net()
    }

    /// Reads the signed-in account, trying again every two seconds up to `attempts` times
    /// while Linux says it is not signed in, or that its sign-in ended (a sign-in finishes a
    /// moment after its redirect). An ended sign-in is told at once.
    pub(crate) fn refresh_signed_in(self: &Arc<Self>, attempts: u32) {
        let account = Arc::downgrade(self);
        let report = Arc::clone(&self.report);
        tokio::spawn(async move {
            let mut was_ended = false;
            for attempt in 1..=attempts {
                if attempt > 1 {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
                let Some(account) = account.upgrade() else {
                    return;
                };
                match account.runtime.signed_in_account().await {
                    Ok(Some(signed_in)) if !signed_in.has_login_ended => {
                        tracing::info!(instance = %account.id, "Claude Code is signed in");
                        let email = signed_in.email.clone();
                        account.remember_signed_in(Some(signed_in));
                        report(RuntimeUpdate::SignedIn {
                            email: Some(email),
                            has_ended: false,
                        });
                        return;
                    }
                    Ok(Some(signed_in)) => {
                        if !was_ended {
                            was_ended = true;
                            tracing::info!(instance = %account.id, "Claude Code's sign-in has ended");
                        }
                        let email = signed_in.email.clone();
                        account.remember_signed_in(Some(signed_in));
                        report(RuntimeUpdate::SignedIn {
                            email: Some(email),
                            has_ended: true,
                        });
                    }
                    Ok(None) if attempt == attempts => {
                        account.remember_signed_in(None);
                        report(RuntimeUpdate::SignedIn {
                            email: None,
                            has_ended: false,
                        });
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::debug!(instance = %account.id, error = %Chain(&error), "cannot read the signed-in account");
                        return;
                    }
                }
            }
        });
    }

    /// The MCP connections the account's conversations hold open now.
    pub(crate) fn mcp_connections(&self) -> usize {
        self.mcp.open_connections()
    }

    /// Who Claude Code was last read to be signed in as, and its plan, even once Linux
    /// stopped.
    pub(crate) fn last_signed_in(&self) -> Option<SignedInAccount> {
        self.signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn remember_signed_in(&self, signed_in: Option<SignedInAccount>) {
        *self
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = signed_in;
    }

    /// The proxy's health right now, and a stop or failure if Linux is not up any more, for
    /// an account that just started.
    pub(crate) fn current(&self) -> (ProxyHealth, Option<RuntimeUpdate>) {
        let state = self.runtime.state().borrow().clone();
        let health = mapping::proxy_health(*self.runtime.net().health().borrow());
        (health, follow::lifecycle(&state, &self.command))
    }
}
