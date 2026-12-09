//! The paired phones that follow a host's terminal (`ChatHost.phoneTerminals`), so that the
//! computer's window shows who else sees it and who typed there lately. A phone only reads the
//! terminal as the daemon does and types into it: it never resizes it or takes it from a window.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ChatHostPhone, PhoneName};
use jiff::Timestamp;

use super::host::Host;

/// A phone's typing moves `typedAt` at most this often, so that each key does not tell the app
/// the whole host again.
const TYPED_EVERY: Duration = Duration::from_secs(1);

/// One opening of the terminal by a phone.
pub(crate) struct PhoneOpening {
    id: u64,
    pub(crate) terminal: ChatHostPhone,
}

/// A phone's place among those following the terminal; dropping it takes the phone off.
pub(crate) struct PhoneSeat {
    host: Arc<Host>,
    id: u64,
}

impl Host {
    /// `phone`, called `name` here, follows the terminal from now on, under the opening `id`.
    pub(crate) fn phone_opened(self: &Arc<Self>, id: u64, phone: String, name: &str) -> PhoneSeat {
        let mut state = self.lock();
        state.phone_terminals.push(PhoneOpening {
            id,
            terminal: ChatHostPhone {
                phone,
                name: PhoneName::new(name),
                typed_at: None,
            },
        });
        self.publish(&state);
        PhoneSeat {
            host: Arc::clone(self),
            id,
        }
    }

    /// Whether a window of the app watches the terminal now.
    pub(crate) fn is_terminal_watched(&self) -> bool {
        self.lock().has_window()
    }
}

impl PhoneSeat {
    pub(crate) fn host(&self) -> &Arc<Host> {
        &self.host
    }

    /// The phone pressed a key or pasted text.
    pub(crate) fn typed(&self) {
        let now = Timestamp::now();
        let mut state = self.host.lock();
        let Some(opening) = state
            .phone_terminals
            .iter_mut()
            .find(|opening| opening.id == self.id)
        else {
            return;
        };
        let is_due = opening.terminal.typed_at.is_none_or(|at| {
            now.duration_since(at)
                .try_into()
                .is_ok_and(|since: Duration| since >= TYPED_EVERY)
        });
        if is_due {
            opening.terminal.typed_at = Some(now);
            self.host.publish(&state);
        }
    }
}

impl Drop for PhoneSeat {
    fn drop(&mut self) {
        let mut state = self.host.lock();
        let before = state.phone_terminals.len();
        state
            .phone_terminals
            .retain(|opening| opening.id != self.id);
        if state.phone_terminals.len() != before {
            self.host.publish(&state);
        }
    }
}
