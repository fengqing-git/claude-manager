import { describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { isMac, isWindows, shortcutLabel } from './platform';

describe('platform', () => {
  it('recognizes the Windows webview', () => {
    pretendPlatform('windows');
    expect(isWindows()).toBe(true);
    expect(isMac()).toBe(false);
  });

  it('recognizes the macOS webview', () => {
    pretendPlatform('mac');
    expect(isWindows()).toBe(false);
    expect(isMac()).toBe(true);
  });

  it('assumes macOS without a navigator', () => {
    vi.stubGlobal('navigator', undefined);
    try {
      expect(isWindows()).toBe(false);
      expect(isMac()).toBe(true);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe('shortcutLabel', () => {
  it('keeps the macOS symbols on macOS', () => {
    pretendPlatform('mac');
    expect(shortcutLabel('⇧⌘F')).toBe('⇧⌘F');
    expect(shortcutLabel('Esc  ⌘⌫')).toBe('Esc  ⌘⌫');
  });

  it('spells shortcuts out in Windows order', () => {
    pretendPlatform('windows');
    expect(shortcutLabel('⇧⌘F')).toBe('Ctrl+Shift+F');
    expect(shortcutLabel('⌥⌘R')).toBe('Ctrl+Alt+R');
    expect(shortcutLabel('⌘+')).toBe('Ctrl++');
    expect(shortcutLabel('⌘−')).toBe('Ctrl+-');
    expect(shortcutLabel('⌥⌘.')).toBe('Ctrl+Alt+.');
    // ⌃⌘ both become Ctrl, as the native menu's Ctrl+CmdOrCtrl does.
    expect(shortcutLabel('⌃⌘S')).toBe('Ctrl+S');
  });

  it('names keys that macOS draws as symbols', () => {
    pretendPlatform('windows');
    expect(shortcutLabel('⌘⌫')).toBe('Ctrl+Backspace');
    expect(shortcutLabel('↩')).toBe('Enter');
    expect(shortcutLabel('⌥⌫')).toBe('Alt+Backspace');
  });

  it('keeps chords apart and leaves plain keys alone', () => {
    pretendPlatform('windows');
    expect(shortcutLabel('Esc  ⌘⌫')).toBe('Esc  Ctrl+Backspace');
    expect(shortcutLabel('⌘↑ ⌘↓')).toBe('Ctrl+↑ Ctrl+↓');
    expect(shortcutLabel('Tab')).toBe('Tab');
    expect(shortcutLabel('空白鍵')).toBe('空白鍵');
  });
});
