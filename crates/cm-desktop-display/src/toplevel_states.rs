//! The states an `xdg_toplevel.configure` carries.

/// `xdg_toplevel.state` values.
const MAXIMIZED: u32 = 1;
const FULLSCREEN: u32 = 2;
const ACTIVATED: u32 = 4;
const TILED_LEFT: u32 = 5;
const TILED_RIGHT: u32 = 6;
const TILED_TOP: u32 = 7;
const TILED_BOTTOM: u32 = 8;
/// The `xdg_wm_base` version that added the tiled states.
const TILED_SINCE: u32 = 2;

/// What this computer says about a toplevel's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ToplevelStates {
    pub activated: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl ToplevelStates {
    /// The configure's state array. Every window is also tiled on all four sides: Chromium
    /// then draws square, opaque corners without a shadow inset, as this computer's window
    /// frame needs (transparent corners show as black wedges on the Mac).
    pub fn to_bytes(self, version: u32) -> Vec<u8> {
        let mut values = Vec::new();
        if version >= TILED_SINCE {
            values.extend([TILED_LEFT, TILED_RIGHT, TILED_TOP, TILED_BOTTOM]);
        }
        if self.maximized {
            values.push(MAXIMIZED);
        }
        if self.fullscreen {
            values.push(FULLSCREEN);
        }
        if self.activated {
            values.push(ACTIVATED);
        }
        values.into_iter().flat_map(u32::to_ne_bytes).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(bytes: &[u8]) -> Vec<u32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| u32::from_ne_bytes(*chunk))
            .collect()
    }

    #[test]
    fn tiles_every_window_when_the_client_knows_tiling() {
        let states = ToplevelStates {
            activated: true,
            maximized: false,
            fullscreen: false,
        };
        assert_eq!(values(&states.to_bytes(5)), vec![5, 6, 7, 8, 4]);
    }

    #[test]
    fn leaves_tiling_out_for_version_one() {
        let states = ToplevelStates {
            activated: false,
            maximized: true,
            fullscreen: true,
        };
        assert_eq!(values(&states.to_bytes(1)), vec![1, 2]);
    }
}
