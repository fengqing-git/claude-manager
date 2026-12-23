import { render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { isValidChord } from '@/lib/keyChord';
import { pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import {
  accountShortcut,
  isAppShortcut,
  matchesShortcut,
  SHORTCUTS,
  type Shortcut,
  tabShortcut,
  useShortcuts,
} from './shortcuts';

type Name = keyof typeof SHORTCUTS;

/** The keys each command has on each platform, written out by hand. */
const TABLE: Record<Name, [mac: string, windows: string]> = {
  newAccount: ['⌘N', 'Ctrl+Shift+N'],
  overview: ['⌥⌘0', 'Ctrl+Shift+H'],
  start: ['⌥⌘R', 'Ctrl+Shift+R'],
  stop: ['⌥⌘.', 'Ctrl+Shift+.'],
  claudeTab: ['⌘T', 'Ctrl+Shift+T'],
  shellTab: ['⌥⌘T', 'Ctrl+Shift+`'],
  closeTab: ['⌘W', 'Ctrl+Shift+W'],
  reopenTab: ['⇧⌘T', 'Ctrl+Shift+U'],
  previousTab: ['⇧⌘[', 'Ctrl+Shift+Tab'],
  nextTab: ['⇧⌘]', 'Ctrl+Tab'],
  find: ['⌘F', 'Ctrl+Shift+F'],
  findNext: ['⌘G', 'F3'],
  findPrevious: ['⇧⌘G', 'Shift+F3'],
  clear: ['⌘K', 'Ctrl+Shift+K'],
  fontBigger: ['⌘+', 'Ctrl+='],
  fontSmaller: ['⌘−', 'Ctrl+-'],
  fontReset: ['⌘0', 'Ctrl+0'],
  settings: ['⌘,', 'Ctrl+,'],
  sidebar: ['⌃⌘S', 'Ctrl+Shift+S'],
  shareFolder: ['⇧⌘O', 'Ctrl+Shift+O'],
  quit: ['⌘Q', 'Ctrl+Shift+Q'],
};

const names = Object.keys(TABLE) as Name[];
const positions = [1, 2, 3, 4, 5, 6, 7, 8, 9];
const every: Shortcut[] = [
  ...Object.values(SHORTCUTS),
  ...positions.map(tabShortcut),
  ...positions.map(accountShortcut),
];
const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');

describe('shortcuts on macOS', () => {
  it('keep the keys they always had', () => {
    pretendPlatform('mac');
    expect(Object.keys(SHORTCUTS).sort()).toEqual([...names].sort());
    for (const name of names) {
      const [mac, windows] = TABLE[name];
      expect(SHORTCUTS[name].display, name).toBe(mac);
      expect(matchesShortcut(pressChord(mac), SHORTCUTS[name]), name).toBe(true);
      expect(matchesShortcut(pressChord(windows), SHORTCUTS[name]), name).toBe(false);
    }
    expect(tabShortcut(3).display).toBe('⌘3');
    expect(accountShortcut(3).display).toBe('⌥⌘3');
  });

  it('give every ⌘ combination they use to the app, and nothing else', () => {
    pretendPlatform('mac');
    expect(isAppShortcut(pressChord('⌘T'))).toBe(true);
    expect(isAppShortcut(pressChord('⌥⌘5'))).toBe(true);
    expect(isAppShortcut(pressChord('⌃C'))).toBe(false);
  });
});

describe('shortcuts on Windows', () => {
  it('follow Windows Terminal, and show the keys they answer to', () => {
    pretendPlatform('windows');
    for (const name of names) {
      const [mac, windows] = TABLE[name];
      expect(SHORTCUTS[name].display, name).toBe(windows);
      expect(matchesShortcut(pressChord(windows), SHORTCUTS[name]), name).toBe(true);
      expect(matchesShortcut(pressChord(mac), SHORTCUTS[name]), name).toBe(false);
    }
    expect(tabShortcut(3).display).toBe('Ctrl+3');
    expect(accountShortcut(3).display).toBe('Ctrl+Shift+3');
  });

  it('leave Ctrl with a letter, and AltGr, to the program in a terminal', () => {
    pretendPlatform('windows');
    for (const letter of LETTERS) {
      expect(isAppShortcut(pressChord(`Ctrl+${letter}`)), letter).toBe(false);
      expect(isAppShortcut(pressChord(`Ctrl+Alt+${letter}`)), letter).toBe(false);
    }
    expect(isAppShortcut(pressChord('Ctrl+Shift+T'))).toBe(true);
    // ⌘ is the Windows key there, which belongs to Windows.
    expect(isAppShortcut(pressChord('⌘T'))).toBe(false);
  });

  it('never use Ctrl+Alt, which is AltGr on many keyboards', () => {
    for (const shortcut of every) {
      expect(shortcut.windows).not.toMatch(/Ctrl\+(Shift\+)?Alt\+|Alt\+.*Ctrl\+/);
      expect(shortcut.mac.includes('⌃') && shortcut.mac.includes('⌥')).toBe(false);
    }
  });
});

describe('every shortcut', () => {
  it('can be matched on both platforms', () => {
    for (const shortcut of every) {
      expect(isValidChord(shortcut.mac), shortcut.mac).toBe(true);
      expect(isValidChord(shortcut.windows), shortcut.windows).toBe(true);
    }
  });

  it('answers to the keys it shows, and no two answer to the same keys', () => {
    for (const platform of ['mac', 'windows'] as const) {
      pretendPlatform(platform);
      for (const shortcut of every) {
        const pressed = pressChord(shortcut.display);
        const answering = every.filter((candidate) => matchesShortcut(pressed, candidate));
        expect(
          answering.map((candidate) => candidate.display),
          `${platform} ${shortcut.display}`,
        ).toEqual([shortcut.display]);
      }
    }
  });
});

describe('the window’s keys', () => {
  function Workspace({ start }: { start: () => void }) {
    useShortcuts([{ shortcut: SHORTCUTS.start, run: start }]);
    return null;
  }

  const press = (chord: string) => {
    const event = new KeyboardEvent('keydown', { cancelable: true, ...pressChord(chord) });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  };

  it('open and close one conversation however long they are held, and step on through tabs', () => {
    pretendPlatform('mac');
    const close = vi.fn();
    const open = vi.fn();
    const reopen = vi.fn();
    const next = vi.fn();
    function Tabs() {
      useShortcuts([
        { shortcut: SHORTCUTS.closeTab, run: close },
        { shortcut: SHORTCUTS.claudeTab, run: open },
        { shortcut: SHORTCUTS.reopenTab, run: reopen },
        { shortcut: SHORTCUTS.nextTab, run: next },
      ]);
      return null;
    }
    const view = render(<Tabs />);
    const hold = (chord: string) => {
      for (const repeat of [false, true, true]) {
        const event = new KeyboardEvent('keydown', {
          cancelable: true,
          ...pressChord(chord),
          repeat,
        });
        window.dispatchEvent(event);
        // The key stays the app's: the system does nothing with it either.
        expect(event.defaultPrevented).toBe(true);
      }
    };
    hold('⌘W');
    hold('⌘T');
    hold('⇧⌘T');
    hold('⇧⌘]');
    expect(close).toHaveBeenCalledTimes(1);
    expect(open).toHaveBeenCalledTimes(1);
    expect(reopen).toHaveBeenCalledTimes(1);
    expect(next).toHaveBeenCalledTimes(3);
    view.unmount();
  });

  it('run a shortcut once, and never let the Windows webview reload the app', () => {
    pretendPlatform('windows');
    const start = vi.fn();
    const view = render(<Workspace start={start} />);
    expect(press('Ctrl+Shift+R')).toBe(true);
    expect(start).toHaveBeenCalledTimes(1);
    // Reloading, printing, saving, finding, going back, developer tools: never the browser's.
    for (const chord of [
      'F5',
      'Shift+F5',
      'Ctrl+F5',
      'Ctrl+R',
      'Ctrl+P',
      'Ctrl+S',
      'Ctrl+U',
      'Ctrl+F',
      'F12',
      'Ctrl+Shift+I',
      'Alt+←',
    ]) {
      expect(press(chord), chord).toBe(true);
    }
    expect(start).toHaveBeenCalledTimes(1);
    expect(press('Ctrl+T')).toBe(false);
    view.unmount();
  });

  it('leave the same keys alone on a Mac', () => {
    pretendPlatform('mac');
    const start = vi.fn();
    const view = render(<Workspace start={start} />);
    expect(press('⌥⌘R')).toBe(true);
    expect(start).toHaveBeenCalledTimes(1);
    expect(press('F5')).toBe(false);
    expect(press('⌃R')).toBe(false);
    expect(press('⌘P')).toBe(false);
    view.unmount();
  });
});
