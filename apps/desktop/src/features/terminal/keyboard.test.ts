import { describe, expect, it } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { routeKey, SHIFT_ENTER_SEQUENCE } from './keyboard';

const key = (overrides: Partial<KeyboardEvent>) => ({
  type: 'keydown',
  key: 'a',
  code: 'KeyA',
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  ...overrides,
});

const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');

describe('routeKey on macOS', () => {
  it('leaves ⌘ shortcuts to the app and the system', () => {
    pretendPlatform('mac');
    expect(routeKey(key({ key: 't', code: 'KeyT', metaKey: true }))).toBe('app');
    expect(routeKey(key({ key: 'c', code: 'KeyC', metaKey: true }))).toBe('app');
    expect(routeKey(key({ key: 'c', code: 'KeyC', metaKey: true }), true)).toBe('app');
  });

  it('turns Shift+Enter into the newline sequence Claude Code expects', () => {
    pretendPlatform('mac');
    expect(routeKey(key({ key: 'Enter', shiftKey: true }))).toEqual({ send: SHIFT_ENTER_SEQUENCE });
    expect(routeKey(key({ key: 'Enter' }))).toBe('terminal');
    expect(routeKey(key({ key: 'Enter', shiftKey: true, type: 'keyup' }))).toBe('terminal');
  });

  it('sends Option and Control combinations to the program, selection or not', () => {
    pretendPlatform('mac');
    expect(routeKey(key({ key: 'b', altKey: true }))).toBe('terminal');
    for (const letter of LETTERS) {
      expect(routeKey(pressChord(`⌃${letter}`), true), letter).toBe('terminal');
    }
  });
});

describe('routeKey on Windows', () => {
  it('sends Ctrl with any letter to the program, as Windows Terminal does', () => {
    pretendPlatform('windows');
    for (const letter of LETTERS) {
      if (letter === 'V') continue;
      expect(routeKey(pressChord(`Ctrl+${letter}`)), letter).toBe('terminal');
    }
  });

  it('copies with Ctrl+C only while text is selected, and interrupts otherwise', () => {
    pretendPlatform('windows');
    expect(routeKey(pressChord('Ctrl+C'), false)).toBe('terminal');
    expect(routeKey(pressChord('Ctrl+C'), true)).toBe('copy');
    // The rest of the keystroke stays out of the program too.
    expect(routeKey(pressChord('Ctrl+C', { type: 'keyup' }), true)).toBe('app');
    // Any other key with a selection still reaches the program.
    expect(routeKey(pressChord('Ctrl+D'), true)).toBe('terminal');
  });

  it('always copies with Ctrl+Shift+C and pastes with Ctrl+V or Ctrl+Shift+V', () => {
    pretendPlatform('windows');
    expect(routeKey(pressChord('Ctrl+Shift+C'), false)).toBe('copy');
    expect(routeKey(pressChord('Ctrl+Shift+C'), true)).toBe('copy');
    // The webview pastes the text into the terminal itself.
    expect(routeKey(pressChord('Ctrl+V'))).toBe('app');
    expect(routeKey(pressChord('Ctrl+Shift+V'))).toBe('app');
  });

  it('lets the app’s own shortcuts through, and nothing else with Ctrl+Shift', () => {
    pretendPlatform('windows');
    for (const chord of [
      'Ctrl+Shift+T',
      'Ctrl+Shift+U',
      'Ctrl+Shift+W',
      'Ctrl+Shift+F',
      'Ctrl+Shift+`',
      'Ctrl+Tab',
      'Ctrl+Shift+Tab',
      'Ctrl+=',
      'Ctrl+-',
      'Ctrl+0',
      'Ctrl+,',
      'Ctrl+1',
      'Ctrl+Shift+9',
      'Ctrl+Shift+Q',
    ]) {
      expect(routeKey(pressChord(chord)), chord).toBe('app');
    }
    expect(routeKey(pressChord('Ctrl+Shift+A'))).toBe('terminal');
    expect(routeKey(pressChord('Ctrl+Shift+Y'))).toBe('terminal');
  });

  it('leaves function keys, AltGr typing, and the Windows key to the program', () => {
    pretendPlatform('windows');
    // F3 finds the next match only outside the terminal, so programs keep it.
    expect(routeKey(pressChord('F3'))).toBe('terminal');
    expect(routeKey(pressChord('Shift+F3'))).toBe('terminal');
    // AltGr+Q types @ on a German keyboard.
    expect(routeKey(pressChord('Ctrl+Alt+Q', { key: '@' }))).toBe('terminal');
    expect(routeKey(pressChord('Ctrl+Alt+C', { key: 'ć' }), true)).toBe('terminal');
    expect(routeKey(pressChord('⌘T'))).toBe('terminal');
    expect(routeKey(key({ key: 'b', altKey: true }))).toBe('terminal');
    expect(routeKey(key({ key: 'Enter', shiftKey: true }))).toEqual({ send: SHIFT_ENTER_SEQUENCE });
  });
});
