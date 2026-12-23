import { useEffect, useRef } from 'react';
import { type Chord, type KeyEventLike, matchesChord, platformChord } from '@/lib/keyChord';
import { isWindows } from '@/lib/platform';

/**
 * A command's keys on macOS and on Windows. Windows follows Windows Terminal: the program in a
 * terminal needs Ctrl with a letter, so the app's letter commands add Shift there, and keys a
 * program never uses (Ctrl+, Ctrl+= Ctrl+Tab) stay plain. Never Ctrl+Alt: that is AltGr, which
 * types @ \ { } on many keyboards.
 */
export interface Shortcut {
  readonly mac: Chord;
  readonly windows: Chord;
  /** How menus and tooltips show it on this platform: the chord itself. */
  readonly display: Chord;
}

function shortcut(mac: Chord, windows: Chord): Shortcut {
  return {
    mac,
    windows,
    get display() {
      return platformChord(this) ?? mac;
    },
  };
}

// One line per shortcut, `name: shortcut(macOS, Windows)`: the native menu's items show the
// same keys (src-tauri/src/menu/keys.rs), which a test there checks.
export const SHORTCUTS = {
  newAccount: shortcut('⌘N', 'Ctrl+Shift+N'),
  overview: shortcut('⌥⌘0', 'Ctrl+Shift+H'),
  start: shortcut('⌥⌘R', 'Ctrl+Shift+R'),
  stop: shortcut('⌥⌘.', 'Ctrl+Shift+.'),
  claudeTab: shortcut('⌘T', 'Ctrl+Shift+T'),
  shellTab: shortcut('⌥⌘T', 'Ctrl+Shift+`'),
  closeTab: shortcut('⌘W', 'Ctrl+Shift+W'),
  // Ctrl+Shift+T is Windows Terminal's new tab.
  reopenTab: shortcut('⇧⌘T', 'Ctrl+Shift+U'),
  previousTab: shortcut('⇧⌘[', 'Ctrl+Shift+Tab'),
  nextTab: shortcut('⇧⌘]', 'Ctrl+Tab'),
  find: shortcut('⌘F', 'Ctrl+Shift+F'),
  findNext: shortcut('⌘G', 'F3'),
  findPrevious: shortcut('⇧⌘G', 'Shift+F3'),
  clear: shortcut('⌘K', 'Ctrl+Shift+K'),
  fontBigger: shortcut('⌘+', 'Ctrl+='),
  fontSmaller: shortcut('⌘−', 'Ctrl+-'),
  fontReset: shortcut('⌘0', 'Ctrl+0'),
  settings: shortcut('⌘,', 'Ctrl+,'),
  sidebar: shortcut('⌃⌘S', 'Ctrl+Shift+S'),
  shareFolder: shortcut('⇧⌘O', 'Ctrl+Shift+O'),
  quit: shortcut('⌘Q', 'Ctrl+Shift+Q'),
} as const satisfies Record<string, Shortcut>;

/** ⌥⌘1–9 (Ctrl+Shift+1–9 on Windows): the account in that position in the sidebar. */
export function accountShortcut(position: number): Shortcut {
  return shortcut(`⌥⌘${position}`, `Ctrl+Shift+${position}`);
}

/** ⌘1–9 (Ctrl+1–9 on Windows): the tab in that position. */
export function tabShortcut(position: number): Shortcut {
  return shortcut(`⌘${position}`, `Ctrl+${position}`);
}

/** Held down, these act once: again would close or open one conversation after another. */
const ONCE: ReadonlySet<Shortcut> = new Set([
  SHORTCUTS.claudeTab,
  SHORTCUTS.shellTab,
  SHORTCUTS.closeTab,
  SHORTCUTS.reopenTab,
]);

export function matchesShortcut(event: KeyEventLike, shortcut: Shortcut): boolean {
  const chord = platformChord(shortcut);
  return chord !== null && matchesChord(event, chord);
}

const POSITIONS = [1, 2, 3, 4, 5, 6, 7, 8, 9];
const EVERY_SHORTCUT: readonly Shortcut[] = [
  ...Object.values(SHORTCUTS),
  ...POSITIONS.map(accountShortcut),
  ...POSITIONS.map(tabShortcut),
];

/** Whether `event` is one of the app's shortcuts, on whichever page that one acts. */
export function isAppShortcut(event: KeyEventLike): boolean {
  return EVERY_SHORTCUT.some((candidate) => matchesShortcut(event, candidate));
}

type Binding = { shortcut: Shortcut; run: () => void };
type Layer = { bindings: () => readonly Binding[] };

const layers: Layer[] = [];

function isModalOpen(): boolean {
  return document.querySelector('[data-modal-overlay], [aria-modal="true"]') !== null;
}

/**
 * Keys on which the Windows webview acts as a browser: reloading the whole app (losing what
 * is on screen), printing, saving, finding, going back, opening developer tools. The shell
 * turns them off in WebView2 too (`browser_chrome.rs`); a key the page or the terminal already
 * handled never gets here.
 */
export const BROWSER_KEYS: readonly Chord[] = [
  'F5',
  'Shift+F5',
  'Ctrl+F5',
  'Ctrl+R',
  'Ctrl+Shift+R',
  'Ctrl+P',
  'Ctrl+S',
  'Ctrl+O',
  'Ctrl+U',
  'Ctrl+F',
  'Ctrl+G',
  'Ctrl+Shift+G',
  'Ctrl+H',
  'Ctrl+J',
  'F3',
  'Shift+F3',
  'F7',
  'F12',
  'Ctrl+Shift+I',
  'Ctrl+Shift+J',
  'Ctrl+Shift+C',
  'Alt+←',
  'Alt+→',
];

function handleKeyDown(event: KeyboardEvent): void {
  if (event.defaultPrevented) return;
  if (isWindows() && BROWSER_KEYS.some((chord) => matchesChord(event, chord))) {
    event.preventDefault();
  }
  if (isModalOpen()) return;
  // Later layers (the current page) win over earlier ones (the app shell).
  for (let index = layers.length - 1; index >= 0; index -= 1) {
    for (const binding of layers[index]?.bindings() ?? []) {
      if (matchesShortcut(event, binding.shortcut)) {
        event.preventDefault();
        if (!event.repeat || !ONCE.has(binding.shortcut)) binding.run();
        return;
      }
    }
  }
}

/**
 * Runs what `shortcut` does on the current page, as if its keys were pressed, under the same
 * rules (nothing runs behind an open dialog). The native menu bar's items come through here.
 * Returns whether anything ran.
 */
export function triggerShortcut(shortcut: Shortcut): boolean {
  if (isModalOpen()) return false;
  for (let index = layers.length - 1; index >= 0; index -= 1) {
    for (const binding of layers[index]?.bindings() ?? []) {
      if (binding.shortcut === shortcut) {
        binding.run();
        return true;
      }
    }
  }
  return false;
}

/**
 * Registers keyboard shortcuts while the calling component is mounted. The terminal lets
 * them through (see `routeKey`), so these work while it has focus.
 */
export function useShortcuts(bindings: readonly Binding[], enabled = true): void {
  const latest = useRef(bindings);
  latest.current = bindings;
  useEffect(() => {
    if (!enabled) return;
    const layer: Layer = { bindings: () => latest.current };
    if (layers.length === 0) window.addEventListener('keydown', handleKeyDown);
    layers.push(layer);
    return () => {
      layers.splice(layers.indexOf(layer), 1);
      if (layers.length === 0) window.removeEventListener('keydown', handleKeyDown);
    };
  }, [enabled]);
}
