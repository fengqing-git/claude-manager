//! Where a check runs (`docs/team-dispatch.md`〈任務驗收從允許清單挑〉): one that names no platform
//! where the work is; `linux` in an account's Linux; `mac` or `windows` on this computer when
//! it is one, and nowhere otherwise.

use std::path::PathBuf;

use cm_model::InstanceId;
use cm_proto::WorkPlatform;
use tokio::sync::watch;

use super::super::Team;
use super::super::board::Wish;
use super::command::{self, Ran};
use super::list::Check;
use crate::team::linux::Process;

/// What runs a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Runner {
    /// An account's Linux.
    Linux(InstanceId),
    /// This computer, as the person.
    Here,
    /// It cannot run here; why.
    Nowhere(String),
}

/// Where a check marked `platform` runs, when the work is in `work`'s place: `work` for no
/// platform, `linux` for `linux` (none when no account can), this computer for its own platform.
pub(in crate::team) fn runner(
    platform: Option<WorkPlatform>,
    work: Runner,
    linux: Option<InstanceId>,
) -> Runner {
    match platform {
        None => work,
        Some(WorkPlatform::Linux) => match linux {
            Some(account) => Runner::Linux(account),
            None => Runner::Nowhere(
                "no account of the team can run it in its Linux: none can change the folder"
                    .to_owned(),
            ),
        },
        Some(WorkPlatform::Mac) if cfg!(target_os = "macos") => Runner::Here,
        Some(WorkPlatform::Mac) => Runner::Nowhere("this computer is not a Mac".to_owned()),
        Some(WorkPlatform::Windows) if cfg!(windows) => Runner::Here,
        Some(WorkPlatform::Windows) => {
            Runner::Nowhere("this computer is not a Windows PC".to_owned())
        }
    }
}

impl Team {
    /// Runs `check` with `runner` in `worktree` (the same path on this computer and in the
    /// account's Linux), until it ends, runs out of time or `wish` stops it.
    pub(in crate::team) async fn run_check_with(
        &self,
        runner: &Runner,
        worktree: PathBuf,
        check: &Check,
        origin: String,
        wish: &mut watch::Receiver<Wish>,
    ) -> Ran {
        if let Runner::Nowhere(why) = runner {
            return Ran::did_not_run(why);
        }
        match self.start_check(runner, worktree, check, origin).await {
            Ok(process) => command::follow(process, check.limit, wish).await,
            Err(problem) => {
                tracing::warn!(check = check.id, "a check could not start");
                Ran::did_not_run(&format!("it could not start: {problem}"))
            }
        }
    }

    /// Starts `check` with `runner` in `worktree`; why not, where it cannot run or the Linux or
    /// this computer could not start it.
    pub(super) async fn start_check(
        &self,
        runner: &Runner,
        worktree: PathBuf,
        check: &Check,
        origin: String,
    ) -> Result<Process, String> {
        match runner {
            Runner::Nowhere(why) => Err(why.clone()),
            Runner::Linux(account) => {
                self.linux
                    .open(
                        *account,
                        cm_proto::Program::Shell {
                            argv: Some(vec![
                                "sh".to_owned(),
                                "-lc".to_owned(),
                                check.command.clone(),
                            ]),
                        },
                        worktree,
                        Vec::new(),
                        origin,
                        None,
                    )
                    .await
            }
            Runner::Here => self
                .computer
                .shell(worktree, &check.command)
                .await
                .map_err(|error| error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_runs_where_its_platform_says() {
        let account = InstanceId::generate();
        let other = InstanceId::generate();
        assert_eq!(
            runner(None, Runner::Linux(account), None),
            Runner::Linux(account)
        );
        assert_eq!(runner(None, Runner::Here, None), Runner::Here);
        assert_eq!(
            runner(Some(WorkPlatform::Linux), Runner::Here, Some(other)),
            Runner::Linux(other),
            "an agent's task: the git account's Linux"
        );
        assert!(matches!(
            runner(Some(WorkPlatform::Linux), Runner::Here, None),
            Runner::Nowhere(_)
        ));
        let mac = runner(
            Some(WorkPlatform::Mac),
            Runner::Linux(account),
            Some(account),
        );
        let windows = runner(
            Some(WorkPlatform::Windows),
            Runner::Linux(account),
            Some(account),
        );
        if cfg!(target_os = "macos") {
            assert_eq!(mac, Runner::Here, "an account's task: on this Mac");
            assert_eq!(
                windows,
                Runner::Nowhere("this computer is not a Windows PC".into())
            );
        }
        if cfg!(windows) {
            assert_eq!(windows, Runner::Here);
            assert_eq!(mac, Runner::Nowhere("this computer is not a Mac".into()));
        }
    }
}
