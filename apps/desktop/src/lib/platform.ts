/** Where the interface runs: inside the Tauri shell, or a plain browser during development. */
export type Host = 'tauri' | 'browser';

export function detectHost(): Host {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window ? 'tauri' : 'browser';
}

/**
 * Development only: `?platform=windows` (or `mac`) in the browser preview shows that
 * platform's window chrome and keys, whatever computer the preview runs on.
 */
const previewPlatform: 'windows' | 'mac' | null = (() => {
  if (!import.meta.env.DEV || detectHost() !== 'browser') return null;
  const value = new URLSearchParams(window.location.search).get('platform');
  return value === 'windows' || value === 'mac' ? value : null;
})();

export function isMac(): boolean {
  if (previewPlatform) return previewPlatform === 'mac';
  if (typeof navigator === 'undefined') return true;
  return /Mac|iPhone|iPad/i.test(navigator.userAgent);
}

export function isWindows(): boolean {
  if (previewPlatform) return previewPlatform === 'windows';
  if (typeof navigator === 'undefined') return false;
  return /Windows/i.test(navigator.userAgent);
}

/** Whether the platform's command modifier is held: ⌘ on macOS, Ctrl elsewhere. */
export function hasCommandModifier(event: Pick<KeyboardEvent, 'metaKey' | 'ctrlKey'>): boolean {
  return isMac() ? event.metaKey : event.ctrlKey;
}

const MAC_MODIFIERS = /^[⌃⌥⇧⌘]+/;

/** Keys that macOS writes as symbols, by the name Windows gives them. */
const WINDOWS_KEY_NAMES: Readonly<Record<string, string>> = {
  '⌫': 'Backspace',
  '⌦': 'Delete',
  '↩': 'Enter',
  '⎋': 'Esc',
  '−': '-',
};

function windowsChord(chord: string): string {
  const modifiers = MAC_MODIFIERS.exec(chord)?.[0] ?? '';
  const key = chord.slice(modifiers.length);
  return [
    /[⌃⌘]/.test(modifiers) ? 'Ctrl' : '',
    modifiers.includes('⌥') ? 'Alt' : '',
    modifiers.includes('⇧') ? 'Shift' : '',
    WINDOWS_KEY_NAMES[key] ?? key,
  ]
    .filter(Boolean)
    .join('+');
}

/**
 * A shortcut as this platform writes it. Shortcuts are written the macOS way, such as `⇧⌘F`
 * or `Esc  ⌘⌫`; Windows reads them as `Ctrl+Shift+F` and `Esc  Ctrl+Backspace`.
 */
export function shortcutLabel(keys: string): string {
  if (!isWindows()) return keys;
  return keys
    .split(/(\s+)/)
    .map((part) => (part.trim() ? windowsChord(part) : part))
    .join('');
}
