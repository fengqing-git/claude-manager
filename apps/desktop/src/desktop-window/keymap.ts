import type { Platform } from './protocol';

// `KeyboardEvent.code` (a physical key) to its Linux evdev code (linux/input-event-codes.h),
// which Linux reads with its US layout.

const LETTERS: Readonly<Record<string, number>> = {
  KeyQ: 16,
  KeyW: 17,
  KeyE: 18,
  KeyR: 19,
  KeyT: 20,
  KeyY: 21,
  KeyU: 22,
  KeyI: 23,
  KeyO: 24,
  KeyP: 25,
  KeyA: 30,
  KeyS: 31,
  KeyD: 32,
  KeyF: 33,
  KeyG: 34,
  KeyH: 35,
  KeyJ: 36,
  KeyK: 37,
  KeyL: 38,
  KeyZ: 44,
  KeyX: 45,
  KeyC: 46,
  KeyV: 47,
  KeyB: 48,
  KeyN: 49,
  KeyM: 50,
};

const MAIN: Readonly<Record<string, number>> = {
  Escape: 1,
  Digit1: 2,
  Digit2: 3,
  Digit3: 4,
  Digit4: 5,
  Digit5: 6,
  Digit6: 7,
  Digit7: 8,
  Digit8: 9,
  Digit9: 10,
  Digit0: 11,
  Minus: 12,
  Equal: 13,
  Backspace: 14,
  Tab: 15,
  BracketLeft: 26,
  BracketRight: 27,
  Enter: 28,
  Semicolon: 39,
  Quote: 40,
  Backquote: 41,
  Backslash: 43,
  Comma: 51,
  Period: 52,
  Slash: 53,
  Space: 57,
  CapsLock: 58,
  ScrollLock: 70,
  IntlBackslash: 86,
  IntlRo: 89,
  IntlYen: 124,
  PrintScreen: 99,
  Pause: 119,
  ContextMenu: 127,
  ShiftLeft: 42,
  ShiftRight: 54,
  ControlLeft: 29,
  ControlRight: 97,
  AltLeft: 56,
  AltRight: 100,
  MetaLeft: 125,
  MetaRight: 126,
  OSLeft: 125,
  OSRight: 126,
};

const FUNCTION: Readonly<Record<string, number>> = {
  F1: 59,
  F2: 60,
  F3: 61,
  F4: 62,
  F5: 63,
  F6: 64,
  F7: 65,
  F8: 66,
  F9: 67,
  F10: 68,
  F11: 87,
  F12: 88,
  F13: 183,
  F14: 184,
  F15: 185,
  F16: 186,
  F17: 187,
  F18: 188,
  F19: 189,
  F20: 190,
  F21: 191,
  F22: 192,
  F23: 193,
  F24: 194,
};

const NAVIGATION: Readonly<Record<string, number>> = {
  Home: 102,
  ArrowUp: 103,
  PageUp: 104,
  ArrowLeft: 105,
  ArrowRight: 106,
  End: 107,
  ArrowDown: 108,
  PageDown: 109,
  Insert: 110,
  Delete: 111,
};

const NUMPAD: Readonly<Record<string, number>> = {
  NumLock: 69,
  NumpadMultiply: 55,
  Numpad7: 71,
  Numpad8: 72,
  Numpad9: 73,
  NumpadSubtract: 74,
  Numpad4: 75,
  Numpad5: 76,
  Numpad6: 77,
  NumpadAdd: 78,
  Numpad1: 79,
  Numpad2: 80,
  Numpad3: 81,
  Numpad0: 82,
  NumpadDecimal: 83,
  NumpadEnter: 96,
  NumpadDivide: 98,
  NumpadEqual: 117,
  NumpadComma: 121,
  NumpadParenLeft: 179,
  NumpadParenRight: 180,
};

const INTERNATIONAL: Readonly<Record<string, number>> = {
  Lang5: 85,
  Lang3: 90,
  Lang4: 91,
  Convert: 92,
  KanaMode: 93,
  NonConvert: 94,
  Lang1: 122,
  Lang2: 123,
};

const MEDIA: Readonly<Record<string, number>> = {
  AudioVolumeMute: 113,
  AudioVolumeDown: 114,
  AudioVolumeUp: 115,
  Power: 116,
  BrowserStop: 128,
  Again: 129,
  Props: 130,
  Undo: 131,
  Copy: 133,
  Open: 134,
  Paste: 135,
  Find: 136,
  Cut: 137,
  Help: 138,
  Sleep: 142,
  WakeUp: 143,
  LaunchMail: 155,
  BrowserFavorites: 156,
  BrowserBack: 158,
  BrowserForward: 159,
  Eject: 161,
  MediaTrackNext: 163,
  MediaPlayPause: 164,
  MediaTrackPrevious: 165,
  MediaStop: 166,
  BrowserHome: 172,
  BrowserRefresh: 173,
  BrowserSearch: 217,
  Select: 353,
};

const KEYS: ReadonlyMap<string, number> = new Map(
  [LETTERS, MAIN, FUNCTION, NAVIGATION, NUMPAD, INTERNATIONAL, MEDIA].flatMap((table) =>
    Object.entries(table),
  ),
);

/** On a Mac, ⌘ is Linux's Ctrl, like the Control key itself; Clear (`NumLock`) has no match. */
const MAC: Readonly<Record<string, number | null>> = {
  MetaLeft: 29,
  MetaRight: 97,
  OSLeft: 29,
  OSRight: 97,
  NumLock: null,
};

/** The Linux key code for a physical key, or null for keys Linux has no code for. */
export function linuxKeyCode(code: string, platform: Platform): number | null {
  if (platform === 'macos' && Object.hasOwn(MAC, code)) return MAC[code] ?? null;
  return KEYS.get(code) ?? null;
}

export const LINUX_KEY = {
  leftCtrl: 29,
  leftShift: 42,
  leftAlt: 56,
  capsLock: 58,
  numLock: 69,
  arrowLeft: 105,
  arrowRight: 106,
} as const;

const MODIFIER_CODES: ReadonlySet<string> = new Set([
  'ShiftLeft',
  'ShiftRight',
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'MetaLeft',
  'MetaRight',
  'OSLeft',
  'OSRight',
]);

export function isModifierCode(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

export function isNumpadCode(code: string): boolean {
  return code.startsWith('Numpad');
}
