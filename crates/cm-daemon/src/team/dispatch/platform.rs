//! The platform a task must work on (`docs/team-dispatch.md`〈平台〉): who can build and test
//! for it (a hard condition), how well (the score's P), what the reason says, and the platforms
//! this computer can never serve.

use cm_proto::{TaskPlatform, WorkPlatform};

/// P when the member runs on the platform, or can build and test for both of `linux_and_mac`.
const NATIVE: u32 = 1000;
/// P when the member builds for the platform on this computer (host builds).
const BY_HOST: u32 = 700;
/// P when the member can do only one side of `linux_and_mac`.
const ONE_SIDE: u32 = 500;

/// The platforms `task` needs a member to build and test for, all of them or one.
fn wanted(task: TaskPlatform) -> &'static [WorkPlatform] {
    match task {
        TaskPlatform::Any => &[],
        TaskPlatform::Linux => &[WorkPlatform::Linux],
        TaskPlatform::Mac => &[WorkPlatform::Mac],
        TaskPlatform::Windows => &[WorkPlatform::Windows],
        TaskPlatform::LinuxAndMac => &[WorkPlatform::Linux, WorkPlatform::Mac],
    }
}

/// Whether a member that can build and test for `platforms` may take a task for `task`: any
/// member for `any`, one of the two for `linux_and_mac` (the acceptance matrix checks both).
pub(in crate::team) fn serves(task: TaskPlatform, platforms: &[WorkPlatform]) -> bool {
    let wanted = wanted(task);
    wanted.is_empty() || wanted.iter().any(|platform| platforms.contains(platform))
}

/// The score's P of a member running on `runs_on` that can build and test for `platforms`,
/// with the platform its reason names: none for `any`, nor for one side of `linux_and_mac`.
pub(in crate::team) fn part(
    task: TaskPlatform,
    runs_on: WorkPlatform,
    platforms: &[WorkPlatform],
) -> (u32, Option<WorkPlatform>) {
    match task {
        TaskPlatform::Any => (NATIVE, None),
        TaskPlatform::LinuxAndMac => {
            let sides = [WorkPlatform::Linux, WorkPlatform::Mac]
                .iter()
                .filter(|side| platforms.contains(side))
                .count();
            match sides {
                2 => (NATIVE, Some(WorkPlatform::Mac)),
                1 => (ONE_SIDE, None),
                _ => (0, None),
            }
        }
        TaskPlatform::Linux | TaskPlatform::Mac | TaskPlatform::Windows => {
            let wanted = wanted(task)[0];
            if runs_on == wanted {
                (NATIVE, Some(wanted))
            } else if platforms.contains(&wanted) {
                (BY_HOST, Some(wanted))
            } else {
                (0, None)
            }
        }
    }
}

/// Why nobody on a computer that is `here` could ever take a task for `task`: it needs a
/// platform that is neither Linux (the accounts') nor this computer's.
pub(in crate::team) fn unserved(task: TaskPlatform, here: WorkPlatform) -> Option<String> {
    let missing = wanted(task)
        .iter()
        .find(|platform| **platform != WorkPlatform::Linux && **platform != here)?;
    let computer = match here {
        WorkPlatform::Mac => "a Mac",
        WorkPlatform::Windows => "a Windows PC",
        WorkPlatform::Linux => "Linux",
    };
    Some(format!(
        "this computer is {computer}: nobody here can build or test for {}",
        crate::teams::convert::word(missing)
    ))
}

/// The platform words a refusal names: `linux or mac` for `linux_and_mac`.
pub(in crate::team) fn named(task: TaskPlatform) -> String {
    wanted(task)
        .iter()
        .map(crate::teams::convert::word)
        .collect::<Vec<_>>()
        .join(" or ")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const ACCOUNT: &[WorkPlatform] = &[WorkPlatform::Linux];
    const HOST_BUILDS: &[WorkPlatform] = &[WorkPlatform::Linux, WorkPlatform::Mac];
    const MAC_AGENT: &[WorkPlatform] = &[WorkPlatform::Mac];
    const WINDOWS_AGENT: &[WorkPlatform] = &[WorkPlatform::Windows];

    #[test]
    fn each_row_of_the_hard_condition_table() {
        use TaskPlatform::{Any, Linux, LinuxAndMac, Mac, Windows};
        let rows: [(TaskPlatform, [bool; 4]); 5] = [
            (Any, [true, true, true, true]),
            (Linux, [true, true, false, false]),
            (Mac, [false, true, true, false]),
            (Windows, [false, false, false, true]),
            (LinuxAndMac, [true, true, true, false]),
        ];
        for (task, expected) in rows {
            let got = [ACCOUNT, HOST_BUILDS, MAC_AGENT, WINDOWS_AGENT]
                .map(|platforms| serves(task, platforms));
            assert_eq!(got, expected, "{task:?}");
        }
    }

    #[test]
    fn the_five_rows_of_p_and_the_platform_reason() {
        use WorkPlatform::{Linux, Mac};
        assert_eq!(part(TaskPlatform::Any, Linux, ACCOUNT), (1000, None));
        assert_eq!(
            part(TaskPlatform::Linux, Linux, ACCOUNT),
            (1000, Some(Linux))
        );
        assert_eq!(part(TaskPlatform::Mac, Mac, MAC_AGENT), (1000, Some(Mac)));
        assert_eq!(
            part(TaskPlatform::Mac, Linux, HOST_BUILDS),
            (700, Some(Mac)),
            "host builds"
        );
        assert_eq!(
            part(TaskPlatform::LinuxAndMac, Linux, HOST_BUILDS),
            (1000, Some(Mac)),
            "both sides: the reason names mac"
        );
        assert_eq!(part(TaskPlatform::LinuxAndMac, Linux, ACCOUNT), (500, None));
        assert_eq!(part(TaskPlatform::LinuxAndMac, Mac, MAC_AGENT), (500, None));
        assert_eq!(part(TaskPlatform::Windows, Mac, MAC_AGENT), (0, None));
    }

    #[test]
    fn a_platform_this_computer_never_serves_is_named() {
        use TaskPlatform::{Any, Linux, LinuxAndMac, Mac, Windows};
        for task in [Any, Linux, Mac, LinuxAndMac] {
            assert_eq!(unserved(task, WorkPlatform::Mac), None, "{task:?}");
        }
        assert_eq!(
            unserved(Windows, WorkPlatform::Mac).unwrap(),
            "this computer is a Mac: nobody here can build or test for windows"
        );
        for task in [Any, Linux, Windows] {
            assert_eq!(unserved(task, WorkPlatform::Windows), None, "{task:?}");
        }
        for task in [Mac, LinuxAndMac] {
            assert_eq!(
                unserved(task, WorkPlatform::Windows).unwrap(),
                "this computer is a Windows PC: nobody here can build or test for mac",
                "{task:?}"
            );
        }
        assert_eq!(named(LinuxAndMac), "linux or mac");
        assert_eq!(named(Mac), "mac");
    }
}
