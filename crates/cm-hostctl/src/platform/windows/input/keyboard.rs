//! Typing text and pressing key combinations.

use std::thread;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY,
};

use super::keycodes::{self, SHIFT, Stroke};
use super::{key_input, keyboard_input, send};
use crate::platform::windows::access;
use crate::platform::{KeyCombo, PlatformError};

/// Keystrokes per SendInput batch while typing. Apps read their queue between batches, so
/// long text does not overflow it.
const STROKES_PER_BATCH: usize = 64;
const BATCH_PAUSE: Duration = Duration::from_millis(4);

pub(in crate::platform::windows) fn type_text(text: &str) -> Result<(), PlatformError> {
    access::ensure_input_desktop()?;
    access::ensure_can_type()?;
    let strokes = keycodes::text_strokes(text);
    for (index, batch) in strokes.chunks(STROKES_PER_BATCH).enumerate() {
        if index > 0 {
            thread::sleep(BATCH_PAUSE);
        }
        let inputs: Vec<INPUT> = batch
            .iter()
            .flat_map(|&stroke| stroke_inputs(stroke))
            .collect();
        send(&inputs)?;
    }
    Ok(())
}

pub(in crate::platform::windows) fn press_keys(
    combo: &KeyCombo,
    repeat: u32,
) -> Result<(), PlatformError> {
    let code = keycodes::key_code(&combo.key).ok_or_else(|| {
        PlatformError::Failed(format!("{:?} has no key on a Windows keyboard", combo.key))
    })?;
    access::ensure_input_desktop()?;
    access::ensure_can_type()?;
    let mut modifiers = keycodes::modifier_codes(combo.modifiers);
    if code.needs_shift && !combo.modifiers.shift {
        modifiers.push(SHIFT);
    }
    let presses = repeat.max(1) as usize;
    let mut inputs = Vec::with_capacity(modifiers.len() * 2 + presses * 2);
    inputs.extend(modifiers.iter().map(|&modifier| key_input(modifier, false)));
    for _ in 0..presses {
        inputs.push(key_input(code, false));
        inputs.push(key_input(code, true));
    }
    let ups: Vec<INPUT> = modifiers
        .iter()
        .rev()
        .map(|&modifier| key_input(modifier, true))
        .collect();
    inputs.extend(ups.iter().copied());
    let result = send(&inputs);
    if result.is_err() {
        // Never leave a modifier held down if the batch stopped half way.
        let _ = send(&ups);
    }
    result
}

fn stroke_inputs(stroke: Stroke) -> [INPUT; 2] {
    match stroke {
        Stroke::Unit(unit) => {
            let input = |is_up: bool| {
                keyboard_input(KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: if is_up {
                        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                    } else {
                        KEYEVENTF_UNICODE
                    },
                    ..Default::default()
                })
            };
            [input(false), input(true)]
        }
        Stroke::Key(code) => [key_input(code, false), key_input(code, true)],
    }
}
