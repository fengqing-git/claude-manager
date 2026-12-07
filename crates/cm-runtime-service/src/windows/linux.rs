use super::{
    Peer,
    container::{Container, Impersonation},
    files,
    paths::known,
    permissions,
};
use crate::startup_diagnostics::StartupStage;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

mod chassis;

pub(super) struct LinuxPaths {
    pub(super) directory: PathBuf,
    pub(super) disk: PathBuf,
    pub(super) seed: PathBuf,
    pub(super) variables: PathBuf,
    chassis: Option<chassis::Chassis>,
    _pins: Vec<File>,
}
impl LinuxPaths {
    pub(super) fn prepare(
        peer: &Peer,
        container: &Container,
        request: &crate::linux::Linux,
    ) -> io::Result<Self> {
        let local = known(
            &windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData,
            peer.token.as_raw_handle(),
        )
        .at("locate client LocalAppData")?;
        let directory = local
            .join("dev.zoe.claude-manager/instances")
            .join(request.account.to_string())
            .join("vm");
        let _as_user =
            Impersonation::new(peer.token.as_raw_handle()).at("impersonate Linux storage owner")?;
        let legacy = container
            .legacy_linux_sid()
            .at("derive legacy Linux account SID")?;
        let mut pins = Vec::new();
        let mut cursor = Some(directory.as_path());
        while let Some(path) = cursor {
            pins.push(files::open(path, true).at("pin Linux storage ancestor")?);
            cursor = path.parent();
        }
        let root =
            permissions::writable_handle(&directory, true).at("open Linux VM directory ACL")?;
        if permissions::owner(&root).at("read Linux VM directory owner")? != peer.sid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Linux folder has a foreign owner",
            ))
            .at("validate Linux VM directory owner");
        }
        let mut files = Vec::new();
        let mut open =
            |name: &str, stage: &'static str, resolve: &'static str| -> io::Result<PathBuf> {
                let file = permissions::writable_handle(&directory.join(name), false).at(stage)?;
                if permissions::owner(&file).at("read Linux storage owner")? != peer.sid
                    || file.metadata().at("inspect Linux storage length")?.len() == 0
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "invalid Linux storage owner or length",
                    ))
                    .at("validate Linux storage owner and length");
                }
                let path = files::volume_guid_path(&file)
                    .and_then(|path| crate::launch_path::volume_path(&path))
                    .at(resolve)?;
                files.push(file);
                Ok(path)
            };
        let disk = open(
            "disk.img",
            "open Linux root disk ACL",
            "resolve pinned Linux root disk path",
        )?;
        let seed = open(
            "seed.img",
            "open Linux seed disk ACL",
            "resolve pinned Linux seed disk path",
        )?;
        let variables = open(
            "uefi-vars.fd",
            "open Linux UEFI variables ACL",
            "resolve pinned Linux UEFI variables path",
        )?;
        permissions::migrate_linux_guest(
            &root,
            legacy.pointer(),
            container.package.pointer(),
            0x0012_00a9,
            &peer.sid,
        )
        .at("grant Linux VM directory capability")?;
        for (index, file) in files.iter().enumerate() {
            let access = if index == 1 { 0x0012_0089 } else { 0x0012_019f };
            permissions::migrate_linux_guest(
                file,
                legacy.pointer(),
                container.package.pointer(),
                access,
                &peer.sid,
            )
            .at("grant Linux storage capability")?;
            if index != 1 {
                permissions::low_integrity(file).at("set Linux storage low integrity")?;
            }
        }
        pins.extend(files);
        let chassis = request
            .chassis_table()?
            .map(|bytes| chassis::Chassis::prepare(&directory, peer, container, &bytes))
            .transpose()
            .at("prepare private SMBIOS chassis table")?;
        Ok(Self {
            directory,
            disk,
            seed,
            variables,
            _pins: pins,
            chassis,
        })
    }
}
/// Decided and logged once per process once the hypervisor's features were read. A failed read
/// is not remembered, so the next start reads again, and the same failure is logged only once.
pub(super) fn kernel_irqchip() -> bool {
    struct State {
        chosen: Option<bool>,
        last_error: Option<String>,
    }
    static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(State {
        chosen: None,
        last_error: None,
    });
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(on) = state.chosen {
        return on;
    }
    let features = cm_platform::whpx_irqchip_features();
    let readable = features.is_ok();
    let (on, reason) = crate::linux_cpu_policy::kernel_irqchip(features);
    if readable {
        super::diagnostics::kernel_irqchip(on, &reason);
        state.chosen = Some(on);
    } else if crate::linux_irqchip_fallback::is_new(&mut state.last_error, &reason) {
        super::diagnostics::kernel_irqchip(on, &reason);
    }
    on
}
pub(super) fn arguments(
    request: &crate::linux::Linux,
    paths: &LinuxPaths,
    firmware: &Path,
    kernel_irqchip: bool,
) -> io::Result<Vec<String>> {
    crate::linux_arguments::build(
        request,
        firmware,
        &paths.variables,
        &paths.disk,
        &paths.seed,
        paths.chassis.as_ref().map(|chassis| chassis.path.as_path()),
        kernel_irqchip,
    )
}
pub(super) fn environment(directory: &Path) -> io::Result<Vec<u16>> {
    let system = super::arguments::system_directory()?;
    crate::linux_environment::encode(
        directory
            .to_str()
            .ok_or_else(|| io::Error::other("invalid Linux environment directory"))?,
        system
            .to_str()
            .ok_or_else(|| io::Error::other("invalid Windows system directory"))?,
    )
}
