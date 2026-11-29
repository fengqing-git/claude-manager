use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let command = std::env::args_os().skip(1).collect::<Vec<_>>();
    let result = match command.as_slice() {
        [value, path] if value == "--prepare-install" => {
            return prepared(cm_runtime_service::windows::prepare_install(
                std::path::Path::new(path),
            ));
        }
        [value, path] if value == "--prepare-repair" => {
            cm_runtime_service::windows::prepare_repair(std::path::Path::new(path))
                .map_err(|error| context("check the installation to repair", error))
        }
        [value, path] if value == "--uninstall-for-repair" => {
            cm_runtime_service::windows::uninstall_for_repair(std::path::Path::new(path))
                .map_err(|error| context("remove the runtime service before repairing", error))
        }
        [value, path] if value == "--prune-install" => {
            return pruned(
                cm_runtime_service::windows::prune_install(std::path::Path::new(path)),
                "remove files no release lists",
            );
        }
        [value, path] if value == "--remove-release-folders" => {
            return pruned(
                cm_runtime_service::windows::remove_release_folders(std::path::Path::new(path)),
                "remove the release folders",
            );
        }
        [value, path] if value == "--seal-install" => {
            cm_runtime_service::windows::seal_install(std::path::Path::new(path))
                .map(|changed| println!("handed {changed} paths to Administrators"))
                .map_err(|error| context("hand the installation to Administrators", error))
        }
        [value, path] if value == "--verify-installed-control" => {
            cm_runtime_service::windows::verify_installed_control(std::path::Path::new(path))
                .map_err(|error| context("verify existing installation", error))
        }
        [value] if value == "--service" => cm_runtime_service::windows::run(),
        [value] if value == "--install" => cm_runtime_service::windows::InstalledRelease::current()
            .map_err(|error| context("verify runtime files", error))
            .and_then(|release| {
                cm_runtime_service::windows::install(&release)
                    .map_err(|error| context("install or start runtime service", error))
            }),
        [value] if value == "--uninstall" => {
            cm_runtime_service::windows::InstalledRelease::control_current()
                .and_then(|release| cm_runtime_service::windows::uninstall(&release))
        }
        [value] if value == "--remove-linux-helpers" => {
            return removed_helpers(
                cm_runtime_service::windows::InstalledRelease::control_current().and_then(
                    |release| cm_runtime_service::windows::remove_linux_helpers(&release),
                ),
            );
        }
        [value] if value == "--verify" => cm_runtime_service::windows::InstalledRelease::current()
            .and_then(|release| cm_runtime_service::windows::verify(&release)),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "expected --prepare-install <path>, --prepare-repair <path>, --uninstall-for-repair <path>, --prune-install <path>, --remove-release-folders <path>, --seal-install <path>, --verify-installed-control <path>, --service, --install, --uninstall, --remove-linux-helpers or --verify",
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("runtime service failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Exits with the refusal's code (see `install_refusal`), which the setup program turns into a
/// message naming the folder and what to do; 1 for any other failure.
#[cfg(windows)]
fn prepared(result: std::io::Result<()>) -> ExitCode {
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    let code = cm_runtime_service::install_refusal::Refusal::of(&error).map(|refusal| {
        eprintln!(
            "refusal={} up={} code={}",
            refusal.reason.name(),
            refusal.up,
            refusal.exit_code()
        );
        refusal.exit_code()
    });
    eprintln!(
        "runtime service failed: {}",
        context("prepare installation directory", error)
    );
    match code {
        Some(code) => std::process::exit(code),
        None => ExitCode::FAILURE,
    }
}

/// Counts and fixed reason codes only: the installer's log never names an account or a SID.
/// Exits with 2 when some helper was left because it could not be confirmed as the service's
/// own or could not be removed.
#[cfg(windows)]
fn removed_helpers(result: std::io::Result<cm_runtime_service::windows::Removed>) -> ExitCode {
    match result {
        Ok(removed) => {
            println!("removed {} Linux helper accounts", removed.accounts);
            for reason in &removed.kept {
                println!("kept a Linux helper account: {reason}");
            }
            if removed.is_event_source_kept {
                println!("kept the runtime service's event log source");
            }
            if removed.kept.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(error) => {
            eprintln!(
                "runtime service failed: {}",
                context("remove the Linux helper accounts", error)
            );
            ExitCode::FAILURE
        }
    }
}

/// The most removed files listed one by one in the installer's log.
#[cfg(windows)]
const LISTED: usize = 200;

/// Lists what went, by its path inside the installation. Exits with 2 when some of it waits for
/// the next restart, which the setup program reports as a restart to finish.
#[cfg(windows)]
fn pruned(result: std::io::Result<cm_runtime_service::windows::Pruned>, stage: &str) -> ExitCode {
    match result {
        Ok(pruned) => {
            for name in pruned.removed.iter().take(LISTED) {
                println!("removed {name}");
            }
            if pruned.removed.len() > LISTED {
                println!("removed {} more", pruned.removed.len() - LISTED);
            }
            for name in &pruned.at_restart {
                println!("removes at the next restart: {name}");
            }
            if pruned.at_restart.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(error) => {
            eprintln!("runtime service failed: {}", context(stage, error));
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
/// Puts the Windows error code first; localized system text can be garbled in installer logs.
fn context(stage: &str, error: std::io::Error) -> std::io::Error {
    let message = match error.raw_os_error() {
        Some(code) => format!("{stage}: Windows error {code}: {error}"),
        None => format!("{stage}: {error}"),
    };
    std::io::Error::new(error.kind(), message)
}
#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("runtime service requires Windows");
    ExitCode::FAILURE
}
