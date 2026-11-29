import { isWindows } from './platform';

/**
 * A key combination written the way the platform's menus write it: `⇧⌘F` on macOS,
 * `Ctrl+Shift+F` on Windows. The same text is the binding and the hint shown for it, so the
 * two can't drift apart.
 */
export type Chord = string;

/** A command's keys on each platform; null where a platform has none. */
export interface PlatformChords {
  readonly mac: Chord | null;
  readonly windows: Chord | null;
}

/** The chord this platform uses: Windows', or else macOS's. */
export function platformChord(chords: PlatformChords): Chord | null {
  return isWindows() ? chords.windows : chords.mac;
}

/** A command that answers to several chords on a platform; the first is the one shown. */
export interface PlatformKeys {
  readonly mac: readonly Chord[];
  readonly windows: readonly Chord[];
  /** Also with Shift, which selects as the caret goes or makes no difference. */
  readonly anyShift?: boolean;
}

export function keysHere(keys: PlatformKeys): readonly Chord[] {
  return isWindows() ? keys.windows : keys.mac;
}

/** The chord shown for `keys` on this platform; empty where it has none. */
export function keysLabel(keys: PlatformKeys): Chord {
  return keysHere(keys)[0] ?? '';
}

export type KeyEventLike = Pick<
  KeyboardEvent,
  'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'
>;

export function matchesKeys(event: KeyEventLike, keys: PlatformKeys): boolean {
  const options = { anyShift: keys.anyShift };
  return keysHere(keys).some((chord) => matchesChord(event, chord, options));
}

interface ParsedChord {
  meta: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  /** Keys that type characters match on `event.code`, so ⌥ doesn't turn 1 into ¡. */
  codes: readonly string[];
  /** Keys that type nothing (arrows, Backspace, F3) match on `event.key`. */
  key: string | null;
  /** + is typed with Shift on most layouts, so Shift is ignored for it. */
  ignoresShift: boolean;
}

type Modifier = 'meta' | 'ctrl' | 'alt' | 'shift';

const MAC_MODIFIERS: Readonly<Record<string, Modifier>> = {
  '⌃': 'ctrl',
  '⌥': 'alt',
  '⇧': 'shift',
  '⌘': 'meta',
};

const WINDOWS_MODIFIER = /^(Ctrl|Alt|Shift)\+(?=.)/;
const WINDOWS_MODIFIERS: Readonly<Record<string, Modifier>> = {
  Ctrl: 'ctrl',
  Alt: 'alt',
  Shift: 'shift',
};

const CHARACTER_CODES: ReadonlyMap<string, readonly string[]> = new Map([
  ['+', ['Equal', 'NumpadAdd']],
  ['=', ['Equal', 'NumpadAdd']],
  ['−', ['Minus', 'NumpadSubtract']],
  ['-', ['Minus', 'NumpadSubtract']],
  [',', ['Comma']],
  ['.', ['Period']],
  ['[', ['BracketLeft']],
  [']', ['BracketRight']],
  ['`', ['Backquote']],
]);

/** Named keys, by their macOS symbol or their Windows name. */
const NAMED_KEYS: ReadonlyMap<string, string> = new Map([
  ['←', 'ArrowLeft'],
  ['→', 'ArrowRight'],
  ['↑', 'ArrowUp'],
  ['↓', 'ArrowDown'],
  ['⌫', 'Backspace'],
  ['Backspace', 'Backspace'],
  ['⌦', 'Delete'],
  ['Delete', 'Delete'],
  ['↩', 'Enter'],
  ['Enter', 'Enter'],
  ['Esc', 'Escape'],
  ['Tab', 'Tab'],
]);

const parsed = new Map<Chord, ParsedChord>();

function parse(chord: Chord): ParsedChord {
  const known = parsed.get(chord);
  if (known) return known;
  const modifiers: Record<Modifier, boolean> = {
    meta: false,
    ctrl: false,
    alt: false,
    shift: false,
  };
  let rest = chord;
  while (rest.length > 1) {
    const symbol = MAC_MODIFIERS[rest.charAt(0)];
    const name = WINDOWS_MODIFIER.exec(rest);
    const modifier = symbol ?? WINDOWS_MODIFIERS[name?.[1] ?? ''];
    if (!modifier) break;
    modifiers[modifier] = true;
    rest = rest.slice(symbol ? 1 : (name?.[0].length ?? 1));
  }
  const named = /^F\d{1,2}$/.test(rest) ? rest : (NAMED_KEYS.get(rest) ?? null);
  const codes = /^[A-Z]$/.test(rest)
    ? [`Key${rest}`]
    : /^[0-9]$/.test(rest)
      ? [`Digit${rest}`]
      : (CHARACTER_CODES.get(rest) ?? []);
  if (named === null && codes.length === 0) throw new Error(`Unknown key in the shortcut ${chord}`);
  const result = { ...modifiers, codes, key: named, ignoresShift: codes.includes('Equal') };
  parsed.set(chord, result);
  return result;
}

/**
 * Whether `event` is `chord`, with exactly its modifiers. `anyShift` also takes it with or
 * without Shift, for keys that select as they go (⌥← and ⇧⌥←).
 */
export function matchesChord(
  event: KeyEventLike,
  chord: Chord,
  { anyShift = false }: { anyShift?: boolean } = {},
): boolean {
  const target = parse(chord);
  const isKey = target.key === null ? target.codes.includes(event.code) : event.key === target.key;
  return (
    isKey &&
    event.metaKey === target.meta &&
    event.ctrlKey === target.ctrl &&
    event.altKey === target.alt &&
    (anyShift || target.ignoresShift || event.shiftKey === target.shift)
  );
}

/** Whether `chord` is one this module can match; for tests of shortcut tables. */
export function isValidChord(chord: Chord): boolean {
  try {
    parse(chord);
    return true;
  } catch {
    return false;
  }
}
