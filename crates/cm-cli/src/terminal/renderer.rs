//! Which of Claude Code's two interfaces a session from this terminal draws. The account's
//! launch options ask Claude Code for the fullscreen one; Claude Code in Linux cannot see the
//! terminal on this computer, so the places where its documentation keeps the classic one,
//! and the person's own choice, are told from here.
//! See code.claude.com/docs/en/fullscreen.

use cm_proto::TerminalEnv;

const NO_FLICKER: &str = "CLAUDE_CODE_NO_FLICKER";
const DISABLE_ALTERNATE_SCREEN: &str = "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN";
const FULL_REPAINT: &str = "CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT";
/// What the daemon takes for these switches.
const MAX_SWITCH_LEN: usize = 8;

/// The terminal this session runs in, as far as the renderer cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    /// iTerm2's tmux integration (`tmux -CC`), where the alternate screen and mouse breaks.
    pub(crate) is_tmux_control_mode: bool,
    /// A Windows console reached over SSH, where Claude Code keeps the classic interface.
    pub(crate) is_windows_over_ssh: bool,
    /// A Windows console (ConPTY), which mangles the fullscreen interface's partial redraws.
    pub(crate) is_windows: bool,
}

/// Fills in the renderer switches of `env`: the person's own values from `read`, otherwise
/// what `place` needs. Malformed values of their own are left out.
pub(crate) fn fill(env: &mut TerminalEnv, read: impl Fn(&str) -> Option<String>, place: Place) {
    let own = |name: &str| read(name).filter(|value| is_switch(value));
    let keeps_classic = place.is_tmux_control_mode || place.is_windows_over_ssh;
    env.claude_code_no_flicker = own(NO_FLICKER).or_else(|| keeps_classic.then(|| "0".into()));
    env.claude_code_disable_alternate_screen = own(DISABLE_ALTERNATE_SCREEN);
    env.claude_code_alt_screen_full_repaint =
        own(FULL_REPAINT).or_else(|| place.is_windows.then(|| "1".into()));
}

fn is_switch(value: &str) -> bool {
    (1..=MAX_SWITCH_LEN).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Where this process runs. Inside tmux, asks the tmux server whether its client is in
/// control mode, which is what iTerm2's integration uses.
pub(crate) async fn here() -> Place {
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    Place {
        is_tmux_control_mode: is_set("TMUX") && is_tmux_control_mode().await,
        is_windows_over_ssh: cfg!(windows) && (is_set("SSH_CONNECTION") || is_set("SSH_CLIENT")),
        is_windows: cfg!(windows),
    }
}

async fn is_tmux_control_mode() -> bool {
    let mut command = tokio::process::Command::new("tmux");
    command
        .args(["display-message", "-p", "#{client_control_mode}"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let asked = tokio::time::timeout(std::time::Duration::from_secs(2), command.output()).await;
    matches!(asked, Ok(Ok(output)) if output.status.success() && output.stdout.trim_ascii() == b"1")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: Place = Place {
        is_tmux_control_mode: false,
        is_windows_over_ssh: false,
        is_windows: false,
    };

    fn filled(own: &[(&str, &str)], place: Place) -> TerminalEnv {
        let mut env = TerminalEnv::default();
        fill(
            &mut env,
            |name| {
                own.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            place,
        );
        env
    }

    #[test]
    fn an_ordinary_terminal_leaves_it_to_the_account() {
        assert_eq!(filled(&[], MAC), TerminalEnv::default());
    }

    #[test]
    fn tmux_control_mode_and_windows_over_ssh_keep_the_classic_interface() {
        let tmux = filled(
            &[],
            Place {
                is_tmux_control_mode: true,
                ..MAC
            },
        );
        assert_eq!(tmux.claude_code_no_flicker.as_deref(), Some("0"));
        let ssh = filled(
            &[],
            Place {
                is_windows_over_ssh: true,
                is_windows: true,
                ..MAC
            },
        );
        assert_eq!(ssh.claude_code_no_flicker.as_deref(), Some("0"));
        assert_eq!(
            ssh.claude_code_alt_screen_full_repaint.as_deref(),
            Some("1")
        );
    }

    #[test]
    fn windows_consoles_repaint_whole_frames() {
        let windows = filled(
            &[],
            Place {
                is_windows: true,
                ..MAC
            },
        );
        assert_eq!(windows.claude_code_no_flicker, None);
        assert_eq!(
            windows.claude_code_alt_screen_full_repaint.as_deref(),
            Some("1")
        );
    }

    #[test]
    fn the_persons_own_switches_win() {
        let own = filled(
            &[
                (NO_FLICKER, "1"),
                (DISABLE_ALTERNATE_SCREEN, "1"),
                (FULL_REPAINT, "0"),
            ],
            Place {
                is_tmux_control_mode: true,
                is_windows_over_ssh: false,
                is_windows: true,
            },
        );
        assert_eq!(own.claude_code_no_flicker.as_deref(), Some("1"));
        assert_eq!(
            own.claude_code_disable_alternate_screen.as_deref(),
            Some("1")
        );
        assert_eq!(
            own.claude_code_alt_screen_full_repaint.as_deref(),
            Some("0")
        );
    }

    #[test]
    fn malformed_values_of_their_own_are_left_out() {
        for value in ["", "1 ", "yes please", "123456789"] {
            let env = filled(
                &[(NO_FLICKER, value), (DISABLE_ALTERNATE_SCREEN, value)],
                MAC,
            );
            assert_eq!(env, TerminalEnv::default(), "{value:?}");
        }
    }
}
