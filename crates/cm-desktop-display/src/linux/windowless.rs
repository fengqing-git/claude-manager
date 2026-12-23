//! The session without a window: what the app's processes say about it, look by look, until a
//! window shows again or the session ends (`closing`).

use std::path::Path;
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::ToHost;

use crate::answering;
use crate::app_spec::AppKind;
use crate::closing::{Seen, Verdict};
use crate::linux::reaper;
use crate::linux::state::{Ending, State};

const LOOK_EVERY: Duration = Duration::from_millis(250);

impl State {
    /// A window appeared or went away.
    pub fn windows_changed(&mut self) {
        if self.windows.has_toplevel() {
            self.closing.window_shown();
            return;
        }
        let mains = self.app_mains();
        if self.closing.windows_gone(mains, Instant::now()) {
            self.watch_windowless();
        }
    }

    fn app_mains(&self) -> Vec<(i32, u64)> {
        match &self.app.program {
            Some(program) => reaper::main_processes(program),
            None => Vec::new(),
        }
    }

    fn watch_windowless(&mut self) {
        let armed = self.loop_handle.insert_source(
            Timer::from_duration(LOOK_EVERY),
            |_, _, state: &mut State| state.look_for_a_window(),
        );
        if armed.is_err() {
            eprintln!("cm-desktop-display: cannot watch the app without a window");
        }
    }

    fn look_for_a_window(&mut self) -> TimeoutAction {
        if self.ending.is_some() {
            return TimeoutAction::Drop;
        }
        self.reap();
        let seen = Seen {
            mains: self.app_mains(),
            is_restarting: self.is_app_restarting(),
            is_answering: self.app.kind == AppKind::Claude && is_claude_code_answering(),
        };
        let ending = match self.closing.look(&seen, Instant::now()) {
            Verdict::Settled => return TimeoutAction::Drop,
            Verdict::LookAgain => return TimeoutAction::ToDuration(LOOK_EVERY),
            Verdict::HasQuit => Ending::AppExited,
            Verdict::Windowless => Ending::Windowless,
        };
        // First thing, so that this computer opens the app anew from now on.
        let code = self.presence.exit_code();
        self.send(&ToHost::Exited { code });
        self.ending = Some(ending);
        TimeoutAction::Drop
    }

    fn is_app_restarting(&self) -> bool {
        self.app
            .program
            .as_deref()
            .is_some_and(|program| reaper::is_restarting(program, self.app.kind.spec().command))
    }
}

/// Whether a Claude Code below this session is answering.
fn is_claude_code_answering() -> bool {
    let Some(home) = std::env::var_os("HOME") else {
        return false;
    };
    let registered = Path::new(&home).join(".claude/sessions");
    reaper::descendants().into_iter().any(|pid| {
        std::fs::read(registered.join(format!("{pid}.json")))
            .is_ok_and(|registration| answering::is_answering(&registration, pid))
    })
}
