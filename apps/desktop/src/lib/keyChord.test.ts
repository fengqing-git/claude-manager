import { describe, expect, it } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { isValidChord, keysLabel, matchesChord, matchesKeys, platformChord } from './keyChord';

const press = (patch: Partial<KeyboardEvent>) => ({
  key: '',
  code: '',
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...patch,
});

describe('chords', () => {
  it('read the macOS way, matching where the key sits rather than what it types', () => {
    expect(
      matchesChord(press({ code: 'KeyF', key: 'f', metaKey: true, shiftKey: true }), '⇧⌘F'),
    ).toBe(true);
    expect(
      matchesChord(press({ code: 'KeyF', key: 'ㄑ', metaKey: true, shiftKey: true }), '⇧⌘F'),
    ).toBe(true);
    expect(
      matchesChord(press({ code: 'Digit1', key: '¡', metaKey: true, altKey: true }), '⌥⌘1'),
    ).toBe(true);
    expect(
      matchesChord(press({ code: 'KeyS', key: 's', metaKey: true, ctrlKey: true }), '⌃⌘S'),
    ).toBe(true);
    expect(matchesChord(press({ code: 'KeyF', key: 'f', metaKey: true }), '⇧⌘F')).toBe(false);
    expect(
      matchesChord(press({ code: 'KeyF', key: 'f', ctrlKey: true, shiftKey: true }), '⇧⌘F'),
    ).toBe(false);
  });

  it('read the Windows way, with exactly the modifiers written', () => {
    const ctrlShiftT = press({ code: 'KeyT', key: 'T', ctrlKey: true, shiftKey: true });
    expect(matchesChord(ctrlShiftT, 'Ctrl+Shift+T')).toBe(true);
    expect(matchesChord({ ...ctrlShiftT, shiftKey: false }, 'Ctrl+Shift+T')).toBe(false);
    expect(matchesChord({ ...ctrlShiftT, altKey: true }, 'Ctrl+Shift+T')).toBe(false);
    expect(matchesChord({ ...ctrlShiftT, metaKey: true }, 'Ctrl+Shift+T')).toBe(false);
    expect(
      matchesChord(
        press({ code: 'Backquote', key: '~', ctrlKey: true, shiftKey: true }),
        'Ctrl+Shift+`',
      ),
    ).toBe(true);
    expect(
      matchesChord(
        press({ code: 'Period', key: '>', ctrlKey: true, shiftKey: true }),
        'Ctrl+Shift+.',
      ),
    ).toBe(true);
  });

  it('take + and = with or without Shift, from the keypad too', () => {
    for (const chord of ['⌘+', 'Ctrl+=']) {
      const modifier = chord.startsWith('⌘') ? { metaKey: true } : { ctrlKey: true };
      expect(matchesChord(press({ code: 'Equal', ...modifier }), chord)).toBe(true);
      expect(matchesChord(press({ code: 'Equal', shiftKey: true, ...modifier }), chord)).toBe(true);
      expect(matchesChord(press({ code: 'NumpadAdd', ...modifier }), chord)).toBe(true);
    }
    expect(matchesChord(press({ code: 'Minus', ctrlKey: true }), 'Ctrl+-')).toBe(true);
    expect(matchesChord(press({ code: 'NumpadSubtract', metaKey: true }), '⌘−')).toBe(true);
  });

  it('match keys that type nothing by their name', () => {
    expect(matchesChord(press({ key: 'F3', code: 'F3' }), 'F3')).toBe(true);
    expect(matchesChord(press({ key: 'F3', code: 'F3', shiftKey: true }), 'Shift+F3')).toBe(true);
    expect(matchesChord(press({ key: 'F3', code: 'F3', shiftKey: true }), 'F3')).toBe(false);
    expect(matchesChord(press({ key: 'Tab', code: 'Tab', ctrlKey: true }), 'Ctrl+Tab')).toBe(true);
    expect(matchesChord(press({ key: 'Backspace', metaKey: true }), '⌘⌫')).toBe(true);
    expect(matchesChord(press({ key: 'ArrowLeft', altKey: true }), 'Alt+←')).toBe(true);
    expect(matchesChord(press({ key: 'Delete' }), 'Delete')).toBe(true);
    expect(matchesChord(press({ key: 'Escape' }), 'Esc')).toBe(true);
  });

  it('take Shift either way only when asked to', () => {
    const selecting = press({ key: 'ArrowLeft', ctrlKey: true, shiftKey: true });
    expect(matchesChord(selecting, 'Ctrl+←')).toBe(false);
    expect(matchesChord(selecting, 'Ctrl+←', { anyShift: true })).toBe(true);
    expect(matchesChord({ ...selecting, altKey: true }, 'Ctrl+←', { anyShift: true })).toBe(false);
  });

  it('refuse keys they cannot match', () => {
    expect(isValidChord('Ctrl+Shift+T')).toBe(true);
    expect(isValidChord('⌥⌘0')).toBe(true);
    expect(isValidChord('Ctrl+Space')).toBe(false);
    expect(isValidChord('toString')).toBe(false);
    expect(() => matchesChord(press({}), 'Ctrl+?')).toThrow(/Ctrl\+\?/);
  });
});

describe('platform keys', () => {
  const refresh = { mac: ['⌘R'], windows: ['F5', 'Ctrl+R'] };

  it('are macOS’s on a Mac', () => {
    pretendPlatform('mac');
    expect(platformChord({ mac: '⌘T', windows: 'Ctrl+Shift+T' })).toBe('⌘T');
    expect(keysLabel(refresh)).toBe('⌘R');
    expect(matchesKeys(press({ code: 'KeyR', metaKey: true }), refresh)).toBe(true);
    expect(matchesKeys(press({ key: 'F5' }), refresh)).toBe(false);
  });

  it('are Windows’ own on Windows, the first one shown', () => {
    pretendPlatform('windows');
    expect(platformChord({ mac: '⌘T', windows: 'Ctrl+Shift+T' })).toBe('Ctrl+Shift+T');
    expect(platformChord({ mac: '⌘G', windows: null })).toBeNull();
    expect(keysLabel(refresh)).toBe('F5');
    expect(keysLabel({ mac: ['⌘R'], windows: [] })).toBe('');
    expect(matchesKeys(press({ key: 'F5' }), refresh)).toBe(true);
    expect(matchesKeys(press({ code: 'KeyR', ctrlKey: true }), refresh)).toBe(true);
    expect(matchesKeys(press({ code: 'KeyR', metaKey: true }), refresh)).toBe(false);
  });
});
