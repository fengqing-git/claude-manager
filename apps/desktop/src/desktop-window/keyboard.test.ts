import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DesktopApp } from '@/ipc/types';
import { Keyboard, type KeyLike } from './keyboard';
import { linuxKeyCode } from './keymap';
import type { InputMessage, Platform, WindowCommand } from './protocol';

type Sent = InputMessage | 'paste' | 'plain paste' | WindowCommand;

interface Keys {
  shift?: boolean;
  ctrl?: boolean;
  alt?: boolean;
  meta?: boolean;
  repeat?: boolean;
  key?: string;
  keyCode?: number;
  composing?: boolean;
  capsLock?: boolean;
  numLock?: boolean;
  time?: number;
}

function key(code: string, keys: Keys = {}): KeyLike & { prevented: boolean } {
  const event = {
    code,
    key: keys.key ?? (code.startsWith('Key') ? code.slice(3).toLowerCase() : code),
    repeat: keys.repeat ?? false,
    isComposing: keys.composing ?? false,
    keyCode: keys.keyCode ?? 0,
    metaKey: keys.meta ?? false,
    ctrlKey: keys.ctrl ?? false,
    altKey: keys.alt ?? false,
    shiftKey: keys.shift ?? false,
    timeStamp: keys.time ?? 0,
    getModifierState: (name: string) =>
      name === 'CapsLock'
        ? (keys.capsLock ?? false)
        : name === 'NumLock'
          ? (keys.numLock ?? false)
          : false,
    prevented: false,
    preventDefault() {
      event.prevented = true;
    },
  };
  return event;
}

function keyboard(platform: Platform, textActive = false, app: DesktopApp = 'claude') {
  const sent: Sent[] = [];
  const state = { textActive };
  const board = new Keyboard(
    platform,
    {
      input: (event) => sent.push(event),
      paste: (isPlain) => sent.push(isPlain ? 'plain paste' : 'paste'),
      command: (command) => sent.push(command),
    },
    () => state.textActive,
    app,
  );
  const keys = () =>
    sent.map((entry) =>
      typeof entry === 'string'
        ? entry
        : entry.type === 'key'
          ? `${entry.pressed ? '+' : '-'}${entry.code}`
          : entry.type,
    );
  /** The keys, each with its time. */
  const timed = () =>
    sent.flatMap((entry) =>
      typeof entry !== 'string' && entry.type === 'key'
        ? [`${entry.pressed ? '+' : '-'}${entry.code}@${entry.time ?? '?'}`]
        : [],
    );
  return { board, sent, keys, timed, state };
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Keyboard', () => {
  it('sends a key press and release with the Linux code, and never the repeats', () => {
    const { board, keys } = keyboard('windows');
    const down = key('KeyA');
    board.keydown(down);
    board.keydown(key('KeyA', { repeat: true }));
    board.keyup(key('KeyA'));
    expect(keys()).toEqual(['+30', '-30']);
    expect(down.prevented).toBe(true);
  });

  it('ignores a release for a key it never sent', () => {
    const { board, keys } = keyboard('windows');
    board.keyup(key('KeyB'));
    expect(keys()).toEqual([]);
  });

  it('leaves keys the input method is composing to it', () => {
    const { board, keys } = keyboard('macos', true);
    const composing = key('KeyN', { composing: true });
    const processed = key('Enter', { keyCode: 229 });
    board.keydown(composing);
    board.keydown(processed);
    board.keyup(key('KeyN', { composing: true }));
    expect(keys()).toEqual([]);
    expect(composing.prevented).toBe(false);
    expect(processed.prevented).toBe(false);
  });

  it('keeps ⌘ shortcuts from the app menu even while the input method composes', () => {
    const { board, keys } = keyboard('macos', true);
    const close = key('KeyW', { meta: true, composing: true, keyCode: 229 });
    board.keydown(close);
    expect(close.prevented).toBe(true);
    expect(keys()).toEqual(['close']);
  });

  it('turns ⌘ into Ctrl on a Mac, and Control too', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true }));
    board.keyup(key('MetaLeft'));
    board.keydown(key('ControlRight', { ctrl: true }));
    board.keyup(key('ControlRight'));
    expect(keys()).toEqual(['+29', '-29', '+97', '-97']);
  });

  it('holds Ctrl until both ⌘ and Control are up', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true }));
    board.keydown(key('ControlLeft', { meta: true, ctrl: true }));
    board.keyup(key('MetaLeft', { ctrl: true }));
    expect(keys()).toEqual(['+29']);
    board.keyup(key('ControlLeft'));
    expect(keys()).toEqual(['+29', '-29']);
  });

  it('lets go of a held key when ⌘ goes down, as its keyup would be lost', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('KeyA'));
    board.keydown(key('MetaLeft', { meta: true }));
    board.keyup(key('KeyA', { meta: true }));
    expect(keys()).toEqual(['+30', '-30', '+29']);
  });

  it('pastes with ⌘V, letting go of the held modifiers around the shell’s own Ctrl+V', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('ShiftLeft', { shift: true }));
    board.keydown(key('MetaLeft', { meta: true, shift: true }));
    board.keydown(key('KeyV', { meta: true, shift: true }));
    board.keydown(key('KeyV', { meta: true, shift: true, repeat: true }));
    board.keyup(key('KeyV', { meta: true, shift: true }));
    expect(keys()).toEqual(['+42', '+29', '-42', '-29', 'plain paste', '+42', '+29']);
  });

  it('pastes with Ctrl+V on Windows', () => {
    const { board, keys } = keyboard('windows');
    board.keydown(key('ControlLeft', { ctrl: true }));
    board.keydown(key('KeyV', { ctrl: true }));
    board.keyup(key('KeyV', { ctrl: true }));
    board.keyup(key('ControlLeft'));
    expect(keys()).toEqual(['+29', 'paste', '-29']);
  });

  it('leaves the person’s Ctrl or ⌘ down around a paste when it is the only modifier', () => {
    for (const [code, linux] of [
      ['MetaLeft', 29],
      ['MetaRight', 97],
    ] as const) {
      const { board, keys } = keyboard('macos');
      board.keydown(key(code, { meta: true }));
      board.keydown(key('KeyV', { meta: true }));
      board.keyup(key('KeyV', { meta: true }));
      board.keyup(key(code));
      expect(keys()).toEqual([`+${linux}`, 'paste', `-${linux}`]);
    }
  });

  it('presses only modifiers again after a paste, never a key still down', () => {
    const { board, keys } = keyboard('windows');
    board.keydown(key('ControlLeft', { ctrl: true }));
    board.keydown(key('KeyX', { ctrl: true }));
    board.keydown(key('KeyV', { ctrl: true }));
    board.keydown(key('ShiftLeft', { ctrl: true, shift: true }));
    board.keydown(key('KeyV', { ctrl: true, shift: true }));
    board.keyup(key('KeyX', { ctrl: true, shift: true }));
    expect(keys()).toEqual([
      ...['+29', '+45', 'paste', '+42'],
      ...['-29', '-42', 'plain paste', '+29', '+42'],
      '-45',
    ]);
  });

  it('closes, minimizes and quits with ⌘W, ⌘M and ⌘Q without sending the letter', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true }));
    for (const code of ['KeyW', 'KeyM', 'KeyQ']) board.keydown(key(code, { meta: true }));
    expect(keys()).toEqual(['+29', 'close', 'minimize', 'quit']);
  });

  it('sends ⌘⇧W to Linux as Ctrl+Shift+W', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('ShiftLeft', { shift: true }));
    board.keydown(key('MetaLeft', { meta: true, shift: true }));
    board.keydown(key('KeyW', { meta: true, shift: true }));
    board.keyup(key('KeyW', { meta: true, shift: true }));
    expect(keys()).toEqual(['+42', '+29', '+17', '-17']);
  });

  it('leaves hiding and full screen to macOS', () => {
    const { board, keys } = keyboard('macos');
    const hide = key('KeyH', { meta: true });
    board.keydown(hide);
    board.keydown(key('KeyF', { meta: true, ctrl: true }));
    expect(keys()).toEqual([]);
    expect(hide.prevented).toBe(false);
  });

  it('closes with Alt+F4 on Windows', () => {
    const { board, keys } = keyboard('windows');
    board.keydown(key('AltLeft', { alt: true }));
    board.keydown(key('F4', { alt: true }));
    expect(keys()).toEqual(['+56', 'close']);
  });

  it('sends the Windows key as Super', () => {
    const { board, keys } = keyboard('windows');
    board.keydown(key('MetaLeft', { meta: true }));
    expect(keys()).toEqual(['+125']);
  });

  it('releases everything it sent when the window loses focus', () => {
    const { board, keys } = keyboard('windows');
    board.keydown(key('ShiftLeft', { shift: true }));
    board.keydown(key('KeyA', { shift: true }));
    board.releaseAll();
    board.keyup(key('KeyA'));
    expect(keys()).toEqual(['+42', '+30', '-42', '-30']);
  });

  it('types Option characters through the text field when Linux has one', () => {
    const { board, keys, state } = keyboard('macos', true);
    board.keydown(key('AltLeft', { alt: true }));
    const typed = key('KeyA', { alt: true, key: 'å' });
    board.keydown(typed);
    board.keyup(key('KeyA', { alt: true }));
    board.keyup(key('AltLeft'));
    expect(keys()).toEqual([]);
    expect(typed.prevented).toBe(false);

    state.textActive = false;
    board.keydown(key('AltLeft', { alt: true }));
    board.keydown(key('KeyA', { alt: true, key: 'å' }));
    board.keyup(key('KeyA', { alt: true }));
    board.keyup(key('AltLeft'));
    expect(keys()).toEqual(['+56', '+30', '-30', '-56']);
  });

  it('sends Option with keys that type nothing, such as arrows', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('AltRight', { alt: true }));
    board.keydown(key('ArrowLeft', { alt: true, key: 'ArrowLeft' }));
    board.keyup(key('ArrowLeft', { alt: true }));
    board.keyup(key('AltRight'));
    expect(keys()).toEqual(['+100', '+105', '-105', '-100']);
  });

  it('lets dead keys compose in the text field', () => {
    const { board, keys } = keyboard('windows', true);
    const dead = key('Quote', { key: 'Dead' });
    board.keydown(dead);
    expect(keys()).toEqual([]);
    expect(dead.prevented).toBe(false);
  });

  it('brings Linux’s Caps Lock to this computer’s before a letter', () => {
    const { board, keys } = keyboard('macos');
    board.keydown(key('CapsLock', { capsLock: true }));
    board.keydown(key('KeyA', { capsLock: true }));
    board.keyup(key('KeyA', { capsLock: true }));
    board.keyup(key('CapsLock', { capsLock: false }));
    board.keydown(key('KeyB', { capsLock: false }));
    expect(keys()).toEqual(['+58', '-58', '+30', '-30', '+58', '-58', '+48']);
  });

  it('turns on Num Lock before the keypad on a Mac, and follows Windows', () => {
    const mac = keyboard('macos');
    mac.board.keydown(key('Numpad1'));
    expect(mac.keys()).toEqual(['+69', '-69', '+79']);

    const windows = keyboard('windows');
    windows.board.keydown(key('Numpad1', { numLock: false }));
    windows.board.keydown(key('NumLock', { numLock: true }));
    windows.board.keydown(key('Numpad2', { numLock: true }));
    expect(windows.keys()).toEqual(['+79', '+69', '-69', '+80']);
  });

  it('sends nothing for keys Linux has no code for', () => {
    const { board, keys } = keyboard('windows');
    const fn = key('Fn');
    board.keydown(fn);
    expect(keys()).toEqual([]);
    expect(fn.prevented).toBe(true);
  });
});

describe('Keyboard and when each key happened', () => {
  it('sends a key with the time of its event', () => {
    const { board, timed } = keyboard('windows');
    board.keydown(key('ShiftLeft', { shift: true, time: 100 }));
    board.keydown(key('KeyA', { shift: true, time: 150.5 }));
    board.keyup(key('KeyA', { shift: true, time: 230 }));
    board.keyup(key('ShiftLeft', { time: 260 }));
    expect(timed()).toEqual(['+42@100', '+30@150.5', '-30@230', '-42@260']);
  });

  it('gives a modifier that a key’s event pressed or let go of the time of that event', () => {
    const kept = keyboard('macos', true);
    kept.board.keydown(key('Enter', { shift: true, time: 10 }));
    kept.board.keyup(key('Enter', { time: 90 }));
    expect(kept.timed()).toEqual(['+42@10', '+28@10', '-28@90', '-42@90']);

    const option = keyboard('macos', false, 'chrome');
    option.board.keydown(key('AltLeft', { alt: true, time: 10 }));
    option.board.keydown(key('ArrowLeft', { alt: true, time: 50 }));
    option.board.keyup(key('ArrowLeft', { alt: true, time: 130 }));
    option.board.keydown(key('ArrowUp', { alt: true, time: 200 }));
    option.board.keyup(key('AltLeft', { time: 240 }));
    expect(option.timed()).toEqual([
      ...['+29@50', '+105@50', '-105@130', '-29@130'],
      ...['+56@200', '+103@200', '-56@240'],
    ]);
  });

  it('has no time for what it types or lets go of by itself', () => {
    const paste = keyboard('macos');
    paste.board.keydown(key('ShiftLeft', { shift: true, time: 1 }));
    paste.board.keydown(key('MetaLeft', { shift: true, meta: true, time: 2 }));
    paste.board.keydown(key('KeyV', { shift: true, meta: true, time: 3 }));
    expect(paste.timed()).toEqual(['+42@1', '+29@2', '-42@?', '-29@?', '+42@?', '+29@?']);

    const back = keyboard('macos', false, 'chrome');
    back.board.keydown(key('MetaLeft', { meta: true, time: 1 }));
    back.board.keydown(key('BracketLeft', { meta: true, time: 2 }));
    expect(back.timed()).toEqual([
      '+29@1',
      ...['-29@?', '+56@?', '+105@?', '-105@?', '-56@?', '+29@?'],
    ]);

    const other = keyboard('windows');
    other.board.keydown(key('KeyA', { capsLock: true, time: 5 }));
    other.board.releaseAll();
    expect(other.timed()).toEqual(['+58@?', '-58@?', '+30@5', '-30@?']);
  });
});

describe('Keyboard with ⌘ held on a Mac', () => {
  /** A Mac whose app is told when a key is let go while ⌘ is down, as one already was. */
  function told(app: DesktopApp = 'claude') {
    const mac = keyboard('macos', false, app);
    mac.board.keyup(key('KeyA', { meta: true }));
    expect(mac.keys()).toEqual([]);
    return mac;
  }

  it('holds a key until its own keyup', () => {
    vi.useFakeTimers();
    const { board, timed } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true, time: 1000 }));
    board.keydown(key('KeyC', { meta: true, time: 1060 }));
    board.keyup(key('KeyC', { meta: true, time: 1145 }));
    board.keyup(key('MetaLeft', { time: 1190 }));
    vi.runAllTimers();
    expect(timed()).toEqual(['+29@1000', '+46@1060', '-46@1145', '-29@1190']);
  });

  it('lets go of a key without a keyup before ⌘, with ⌘’s', () => {
    vi.useFakeTimers();
    const { board, timed } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true, time: 1000 }));
    board.keydown(key('KeyC', { meta: true, time: 1060 }));
    board.keyup(key('MetaLeft', { time: 1190 }));
    // Its own comes after ⌘’s: too late for Linux to hear.
    board.keyup(key('KeyC', { time: 1200 }));
    vi.runAllTimers();
    expect(timed()).toEqual(['+29@1000', '+46@1060', '-46@1190', '-29@1190']);
  });

  it('lets go of a key without a keyup before whatever the next key does', () => {
    vi.useFakeTimers();
    const next: [string, Keys, string[]][] = [
      ['KeyC', {}, ['+46']],
      ['KeyV', {}, ['paste']],
      ['ShiftLeft', { shift: true }, ['+42']],
      ['KeyM', {}, ['minimize']],
      ['BracketLeft', {}, ['-29', '+56', '+105', '-105', '-56', '+29']],
      ['KeyH', {}, []],
    ];
    for (const [code, flags, expected] of next) {
      const { board, keys, timed } = keyboard('macos', false, 'chrome');
      board.keydown(key('MetaLeft', { meta: true }));
      board.keydown(key('KeyC', { meta: true, time: 60 }));
      board.keydown(key(code, { ...flags, meta: true, time: 200 }));
      expect(keys(), code).toEqual(['+29', '+46', '-46', ...expected]);
      expect(timed()[2], code).toBe('-46@200');
    }
  });

  it('lets go of a key without a keyup before Linux repeats it, and taps the Mac’s repeats', () => {
    vi.useFakeTimers();
    const { board, keys } = keyboard('macos');
    const repeat = () => board.keydown(key('KeyZ', { meta: true, repeat: true }));
    board.keydown(key('MetaLeft', { meta: true }));
    board.keydown(key('KeyZ', { meta: true }));
    vi.advanceTimersByTime(399);
    repeat();
    expect(keys()).toEqual(['+29', '+44']);
    vi.advanceTimersByTime(1);
    expect(keys()).toEqual(['+29', '+44', '-44']);
    repeat();
    repeat();
    board.keyup(key('MetaLeft'));
    vi.runAllTimers();
    expect(keys()).toEqual(['+29', '+44', '-44', '+44', '-44', '+44', '-44', '-29']);
  });

  it('waits for every keyup once one came, however long, and leaves repeats to Linux', () => {
    vi.useFakeTimers();
    const { board, keys } = told();
    board.keydown(key('MetaLeft', { meta: true }));
    board.keydown(key('KeyZ', { meta: true }));
    vi.advanceTimersByTime(5000);
    board.keydown(key('KeyZ', { meta: true, repeat: true }));
    board.keydown(key('KeyX', { meta: true }));
    expect(keys()).toEqual(['+29', '+44', '+45']);
    board.keyup(key('KeyZ', { meta: true }));
    board.keyup(key('MetaLeft'));
    board.keyup(key('KeyX'));
    expect(keys()).toEqual(['+29', '+44', '+45', '-44', '-29', '-45']);
  });

  it('stops counting down for a key when the keyup of another shows they come', () => {
    vi.useFakeTimers();
    const { board, keys } = keyboard('macos');
    board.keydown(key('MetaLeft', { meta: true }));
    board.keydown(key('KeyZ', { meta: true }));
    board.keyup(key('KeyA', { meta: true }));
    vi.advanceTimersByTime(1000);
    expect(keys()).toEqual(['+29', '+44']);
    board.keyup(key('KeyZ', { meta: true }));
    expect(keys()).toEqual(['+29', '+44', '-44']);
  });

  it('keeps a key that was down before ⌘ until its keyup once one came', () => {
    const { board, keys } = told();
    board.keydown(key('KeyS'));
    board.keydown(key('MetaLeft', { meta: true }));
    board.keyup(key('KeyS', { meta: true }));
    expect(keys()).toEqual(['+31', '+29', '-31']);
  });

  it('lets go of everything with the window’s focus, and of nothing later', () => {
    vi.useFakeTimers();
    for (const { board, keys } of [keyboard('macos'), told()]) {
      board.keydown(key('MetaLeft', { meta: true }));
      board.keydown(key('KeyN', { meta: true }));
      board.releaseAll();
      expect(keys().slice(0, 2)).toEqual(['+29', '+49']);
      expect(keys().slice(2).sort()).toEqual(['-29', '-49']);
      board.keyup(key('KeyN', { meta: true }));
      board.keyup(key('MetaLeft'));
      vi.runAllTimers();
      expect(keys()).toHaveLength(4);
    }
  });

  it('never presses a key again after a paste or a step back while it is down', () => {
    const { board, keys } = told('chrome');
    board.keydown(key('MetaLeft', { meta: true }));
    board.keydown(key('KeyX', { meta: true }));
    board.keydown(key('KeyV', { meta: true }));
    board.keydown(key('BracketLeft', { meta: true }));
    board.keyup(key('KeyX', { meta: true }));
    expect(keys()).toEqual([
      ...['+29', '+45', 'paste'],
      ...['-29', '+56', '+105', '-105', '-56', '+29'],
      '-45',
    ]);
  });

  it('leaves nothing down in Linux, and presses nothing twice, whatever the person does', () => {
    vi.useFakeTimers();
    const flags = { MetaLeft: 'meta', ControlLeft: 'ctrl', AltLeft: 'alt', ShiftLeft: 'shift' };
    const codes = [...Object.keys(flags), 'KeyC', 'KeyV', 'KeyT', 'ArrowLeft', 'BracketLeft'];
    let seed = 7;
    const pick = (count: number) => {
      seed = (seed * 48271) % 2147483647;
      return seed % count;
    };
    for (let round = 0; round < 400; round++) {
      const { board, sent } = keyboard('macos', false, 'chrome');
      const isTold = round % 2 === 0;
      const down = new Set<string>();
      const event = (code: string) => {
        const held = Object.entries(flags).map(([name, flag]) => [flag, down.has(name)]);
        return key(code, Object.fromEntries(held));
      };
      const toggle = (code: string) => {
        if (!down.delete(code)) {
          down.add(code);
          board.keydown(event(code));
        } else if (isTold || !down.has('MetaLeft') || code in flags) {
          board.keyup(event(code));
        }
      };
      for (let step = 0; step < 30; step++) {
        toggle(codes[pick(codes.length)] ?? 'KeyC');
        vi.advanceTimersByTime(pick(200));
      }
      for (const code of [...down]) toggle(code);
      vi.runAllTimers();
      const linux = new Set<number>();
      for (const entry of sent) {
        if (typeof entry === 'string' || entry.type !== 'key') continue;
        expect(linux.has(entry.code), `round ${round}`).toBe(!entry.pressed);
        if (entry.pressed) linux.add(entry.code);
        else linux.delete(entry.code);
      }
      expect([...linux], `round ${round}`).toEqual([]);
    }
  });
});

describe('Keyboard with an input method that takes modifiers (issue #2)', () => {
  /** Holds `modifier` with Sogou Pinyin's keyCode, or ABC's, taps `name` and lets go. */
  function chord(platform: Platform, modifier: 'ShiftLeft' | 'ControlLeft', name: string) {
    return (keyCode: number) => {
      const { board, keys } = keyboard(platform, true);
      const flags: Keys = modifier === 'ShiftLeft' ? { shift: true } : { ctrl: true };
      const down = key(modifier, { ...flags, keyCode });
      board.keydown(down);
      board.keydown(key(name, flags));
      board.keyup(key(name, flags));
      board.keyup(key(modifier, { keyCode }));
      expect(down.prevented).toBe(true);
      return keys();
    };
  }

  const sequences: [Platform, 'ShiftLeft' | 'ControlLeft', string, string[]][] = [
    ['macos', 'ShiftLeft', 'Enter', ['+42', '+28', '-28', '-42']],
    ['macos', 'ShiftLeft', 'ArrowLeft', ['+42', '+105', '-105', '-42']],
    ['macos', 'ControlLeft', 'Enter', ['+29', '+28', '-28', '-29']],
    ['windows', 'ShiftLeft', 'Enter', ['+42', '+28', '-28', '-42']],
    ['windows', 'ControlLeft', 'Enter', ['+29', '+28', '-28', '-29']],
  ];

  it.each(sequences)(
    'on %s sends %s marked 229 after a commit with %s, as ABC does',
    (platform, modifier, name, expected) => {
      const sogou = chord(platform, modifier, name)(229);
      const abc = chord(platform, modifier, name)(modifier === 'ShiftLeft' ? 16 : 17);
      expect(sogou).toEqual(expected);
      expect(abc).toEqual(expected);
    },
  );

  it('presses Shift before a key that has it when the input method kept its keydown', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('Enter', { shift: true }));
    board.keyup(key('Enter', { shift: true }));
    board.keyup(key('ShiftLeft', { keyCode: 229 }));
    expect(keys()).toEqual(['+42', '+28', '-28', '-42']);
  });

  it('presses Control before a key that has it when the input method kept its keydown', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('Enter', { ctrl: true }));
    board.keyup(key('Enter', { ctrl: true }));
    board.keyup(key('ControlLeft'));
    expect(keys()).toEqual(['+29', '+28', '-28', '-29']);
  });

  it('lets go of a modifier pressed for its key with the other Shift’s keyup too', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('ArrowLeft', { shift: true }));
    board.keyup(key('ArrowLeft', { shift: true }));
    board.keyup(key('ShiftRight'));
    expect(keys()).toEqual(['+42', '+105', '-105', '-42']);
  });

  it('lets go of a modifier whose keyup the input method kept, before the next key', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('ShiftLeft', { shift: true, keyCode: 229 }));
    board.keydown(key('ArrowLeft'));
    board.keyup(key('ArrowLeft'));
    expect(keys()).toEqual(['+42', '-42', '+105', '-105']);
  });

  it('lets go of a modifier whose keyup was kept when another key comes up without it', () => {
    const { board, keys } = keyboard('windows', true);
    board.keydown(key('Enter', { shift: true }));
    board.keyup(key('Enter'));
    expect(keys()).toEqual(['+42', '+28', '-28', '-42']);
  });

  it('leaves no modifier pressed for a key once the window loses focus', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('Enter', { shift: true, ctrl: true }));
    board.releaseAll();
    board.keyup(key('Enter', { shift: true, ctrl: true }));
    board.keyup(key('ShiftLeft', { ctrl: true }));
    board.keyup(key('ControlLeft'));
    expect(keys()).toEqual(['+42', '+29', '+28', '-42', '-29', '-28']);
  });

  it('still leaves the composition and the keys confirming a candidate to the input method', () => {
    const { board, keys } = keyboard('macos', true);
    const events = [
      key('KeyN', { keyCode: 229 }),
      key('KeyI', { composing: true, keyCode: 229 }),
      key('ShiftLeft', { shift: true, composing: true, keyCode: 229 }),
      key('Enter', { shift: true, composing: true, keyCode: 229 }),
      key('Space', { composing: true, keyCode: 229 }),
      key('Digit1', { composing: true, keyCode: 229 }),
      key('Comma', { keyCode: 229 }),
    ];
    for (const event of events) board.keydown(event);
    board.keyup(key('ShiftLeft', { keyCode: 229 }));
    expect(keys()).toEqual([]);
    expect(events.some((event) => event.prevented)).toBe(false);
  });

  it('queues Option the input method kept, as its own keydown, until the key it goes with', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('ShiftLeft', { shift: true, alt: true, keyCode: 229 }));
    expect(keys()).toEqual(['+42']);
    board.keydown(key('ArrowLeft', { shift: true, alt: true }));
    board.keyup(key('ArrowLeft', { shift: true, alt: true }));
    board.keyup(key('ShiftLeft', { alt: true }));
    board.keyup(key('AltLeft'));
    expect(keys()).toEqual(['+42', '+56', '+105', '-105', '-42', '-56']);
  });

  it('still types Option characters through the text field', () => {
    const { board, keys } = keyboard('macos', true);
    const typed = key('KeyA', { alt: true, key: 'å' });
    board.keydown(key('AltLeft', { alt: true, keyCode: 229 }));
    board.keydown(typed);
    board.keyup(key('KeyA', { alt: true }));
    board.keyup(key('AltLeft'));
    expect(keys()).toEqual([]);
    expect(typed.prevented).toBe(false);
  });

  it('keeps ⌘ shortcuts as they were when ⌘’s keydown never came', () => {
    const { board, keys } = keyboard('macos', true);
    const hide = key('KeyH', { meta: true });
    board.keydown(key('KeyW', { meta: true }));
    board.keydown(key('KeyV', { meta: true }));
    board.keydown(hide);
    expect(keys()).toEqual(['close', 'paste']);
    expect(hide.prevented).toBe(false);
  });

  it('presses ⌘ as Ctrl before a key that has it, and holds the key as with ⌘ held', () => {
    const { board, keys } = keyboard('macos', true);
    board.keydown(key('KeyA'));
    board.keydown(key('KeyZ', { meta: true }));
    board.keyup(key('MetaLeft'));
    expect(keys()).toEqual(['+30', '-30', '+29', '+44', '-44', '-29']);
  });

  it('leaves the Windows key to its own keydown on Windows', () => {
    const { board, keys } = keyboard('windows', true);
    board.keydown(key('KeyE', { meta: true }));
    board.keyup(key('KeyE'));
    expect(keys()).toEqual(['+18', '-18']);
  });
});

describe('linuxKeyCode', () => {
  it('maps the US keyboard to evdev codes', () => {
    const expected: Record<string, number> = {
      Escape: 1,
      Digit1: 2,
      Digit0: 11,
      Minus: 12,
      Backspace: 14,
      Tab: 15,
      KeyQ: 16,
      KeyP: 25,
      Enter: 28,
      KeyA: 30,
      Semicolon: 39,
      Quote: 40,
      Backquote: 41,
      Backslash: 43,
      KeyZ: 44,
      KeyM: 50,
      Slash: 53,
      Space: 57,
      F1: 59,
      F10: 68,
      F11: 87,
      F12: 88,
      F13: 183,
      F24: 194,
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
      NumpadEnter: 96,
      NumpadDivide: 98,
      NumpadMultiply: 55,
      Numpad0: 82,
      NumpadDecimal: 83,
      IntlBackslash: 86,
      ContextMenu: 127,
      AudioVolumeMute: 113,
      MediaPlayPause: 164,
      ShiftLeft: 42,
      ShiftRight: 54,
      AltLeft: 56,
      AltRight: 100,
      CapsLock: 58,
    };
    for (const [code, linux] of Object.entries(expected)) {
      expect(linuxKeyCode(code, 'windows'), code).toBe(linux);
    }
  });

  it('has a code for every letter, digit and function key', () => {
    const codes = [
      ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((letter) => `Key${letter}`),
      ...'0123456789'.split('').map((digit) => `Digit${digit}`),
      ...Array.from({ length: 24 }, (_, index) => `F${index + 1}`),
    ];
    const linux = codes.map((code) => linuxKeyCode(code, 'macos'));
    expect(linux.every((value) => typeof value === 'number')).toBe(true);
    expect(new Set(linux).size).toBe(codes.length);
  });

  it('maps ⌘ to Ctrl only on a Mac', () => {
    expect(linuxKeyCode('MetaLeft', 'macos')).toBe(29);
    expect(linuxKeyCode('MetaRight', 'macos')).toBe(97);
    expect(linuxKeyCode('MetaLeft', 'windows')).toBe(125);
    expect(linuxKeyCode('NumLock', 'macos')).toBeNull();
  });
});

describe('Keyboard in a Chrome window', () => {
  const chrome = () => keyboard('macos', false, 'chrome');
  const command = (board: Keyboard) => board.keydown(key('MetaLeft', { meta: true }));

  it('sends ⌘W to Linux as Ctrl+W, which closes the tab, and ⇧⌘W as before', () => {
    const { board, keys } = chrome();
    command(board);
    board.keydown(key('KeyW', { meta: true }));
    board.keyup(key('KeyW', { meta: true }));
    board.keydown(key('ShiftLeft', { meta: true, shift: true }));
    board.keydown(key('KeyW', { meta: true, shift: true }));
    board.keyup(key('KeyW', { meta: true, shift: true }));
    expect(keys()).toEqual(['+29', '+17', '-17', '+42', '+17', '-17']);
  });

  it('goes back and forward with ⌘[ and ⌘], letting go of Ctrl around Alt+arrow', () => {
    const { board, keys } = chrome();
    command(board);
    const back = key('BracketLeft', { meta: true });
    board.keydown(back);
    board.keydown(key('BracketLeft', { meta: true, repeat: true }));
    board.keydown(key('BracketRight', { meta: true }));
    board.keyup(key('MetaLeft'));
    expect(back.prevented).toBe(true);
    expect(keys()).toEqual([
      '+29',
      ...['-29', '+56', '+105', '-105', '-56', '+29'],
      ...['-29', '+56', '+106', '-106', '-56', '+29'],
      '-29',
    ]);
  });

  it('moves by a word with ⌥← and ⌥→ instead of leaving the page, and selects with ⇧ too', () => {
    const { board, keys } = chrome();
    const option = { alt: true };
    board.keydown(key('AltLeft', option));
    const left = key('ArrowLeft', option);
    board.keydown(left);
    board.keydown(key('ArrowLeft', { ...option, repeat: true }));
    board.keyup(key('ArrowLeft', option));
    board.keydown(key('ShiftLeft', { ...option, shift: true }));
    board.keydown(key('ArrowRight', { ...option, shift: true }));
    board.keyup(key('ArrowRight', { ...option, shift: true }));
    board.keyup(key('ShiftLeft', option));
    board.keyup(key('AltLeft'));
    expect(left.prevented).toBe(true);
    expect(keys()).toEqual([
      ...['+29', '+105', '-105', '-29'],
      ...['+42', '+29', '+106', '-106', '-29', '-42'],
    ]);
  });

  it('keeps Option as Alt for every other key, whichever came first', () => {
    const { board, keys } = chrome();
    board.keydown(key('AltRight', { alt: true }));
    for (const code of ['ArrowUp', 'ArrowLeft', 'ArrowDown']) {
      board.keydown(key(code, { alt: true }));
      board.keyup(key(code, { alt: true }));
    }
    board.keyup(key('AltRight'));
    expect(keys()).toEqual([
      ...['+100', '+103', '-103'],
      ...['-100', '+29', '+105', '-105'],
      ...['-29', '+100', '+108', '-108'],
      '-100',
    ]);
  });

  it('lets go of a move by a word with the window’s focus', () => {
    const { board, keys } = chrome();
    board.keydown(key('AltLeft', { alt: true }));
    board.keydown(key('ArrowLeft', { alt: true }));
    board.releaseAll();
    board.keydown(key('KeyA'));
    expect(keys().slice(0, 2)).toEqual(['+29', '+105']);
    expect(keys().slice(2, 4).sort()).toEqual(['-105', '-29']);
    expect(keys().slice(4)).toEqual(['+30']);
  });

  it('leaves the arrows with ⌘ or ⌃ and Option as they were', () => {
    for (const [code, other, linux] of [
      ['MetaLeft', { meta: true }, 29],
      ['ControlLeft', { ctrl: true }, 29],
    ] as const) {
      const { board, keys } = chrome();
      board.keydown(key(code, other));
      board.keydown(key('AltLeft', { ...other, alt: true }));
      board.keydown(key('ArrowLeft', { ...other, alt: true }));
      expect(keys().slice(0, 3)).toEqual([`+${linux}`, '+56', '+105']);
    }
  });

  it('pastes plain text with ⇧⌘V, and the whole copy with ⌘V', () => {
    const { board, keys } = chrome();
    command(board);
    board.keydown(key('KeyV', { meta: true }));
    board.keydown(key('ShiftLeft', { meta: true, shift: true }));
    board.keydown(key('KeyV', { meta: true, shift: true }));
    expect(keys().filter((entry) => entry.endsWith('paste'))).toEqual(['paste', 'plain paste']);
  });

  it('quits and minimizes as Claude’s windows do, and keeps the rest of ⌘ as Ctrl', () => {
    const { board, keys } = chrome();
    command(board);
    for (const code of ['KeyT', 'KeyM', 'KeyQ']) board.keydown(key(code, { meta: true }));
    expect(keys()).toEqual(['+29', '+20', '-20', 'minimize', 'quit']);
  });

  it('never lets ⌘W close the window while a dialog of the page is up', () => {
    const { board, keys } = chrome();
    const close = key('KeyW', { meta: true });
    expect(board.windowShortcut(close)).toBe(true);
    expect(close.prevented).toBe(true);
    expect(board.windowShortcut(key('BracketLeft', { meta: true }))).toBe(false);
    expect(keys()).toEqual([]);
  });

  it('leaves ⌘[ to Linux as Ctrl+[ in Claude’s windows', () => {
    const { board, keys } = keyboard('macos');
    command(board);
    board.keydown(key('BracketLeft', { meta: true }));
    board.keyup(key('BracketLeft', { meta: true }));
    expect(keys()).toEqual(['+29', '+26', '-26']);
  });
});

describe('Keyboard in a Chrome window on Windows', () => {
  const FLAGS = { ControlLeft: 'ctrl', ShiftLeft: 'shift', AltLeft: 'alt' } as const;
  type Modifier = keyof typeof FLAGS;
  const chrome = () => keyboard('windows', false, 'chrome');
  const code = (name: string) => linuxKeyCode(name, 'windows');

  /** Holds `modifiers` in turn, taps `name` and lets go; whether every event was prevented. */
  function chord(board: Keyboard, modifiers: Modifier[], name: string): boolean {
    const held: Keys = {};
    const events: ReturnType<typeof key>[] = [];
    const send = (event: ReturnType<typeof key>, isDown: boolean) => {
      events.push(event);
      if (isDown) board.keydown(event);
      else board.keyup(event);
    };
    for (const modifier of modifiers) {
      held[FLAGS[modifier]] = true;
      send(key(modifier, { ...held }), true);
    }
    send(key(name, { ...held }), true);
    send(key(name, { ...held }), false);
    for (const modifier of [...modifiers].reverse()) {
      held[FLAGS[modifier]] = false;
      send(key(modifier, { ...held }), false);
    }
    return events.every((event) => event.prevented);
  }

  const browserKeys: [Modifier[], string][] = [
    [['ControlLeft'], 'KeyW'],
    [['ControlLeft'], 'KeyT'],
    [['ControlLeft', 'ShiftLeft'], 'KeyT'],
    [['ControlLeft'], 'KeyL'],
    [['ControlLeft'], 'KeyR'],
    [['ControlLeft'], 'KeyF'],
    [['ControlLeft'], 'KeyN'],
    [['ControlLeft'], 'Tab'],
    [['ControlLeft', 'ShiftLeft'], 'Tab'],
    [['ControlLeft', 'ShiftLeft'], 'KeyW'],
    [['ControlLeft'], 'BracketLeft'],
    [['AltLeft'], 'ArrowLeft'],
    [['AltLeft'], 'ArrowRight'],
    [[], 'F5'],
    [[], 'F11'],
    [[], 'BrowserBack'],
  ];

  it.each(browserKeys)('sends %j with %s to Linux’s Chrome as it is', (modifiers, name) => {
    const { board, keys } = chrome();
    expect(chord(board, modifiers, name)).toBe(true);
    expect(keys()).toEqual([
      ...modifiers.map((modifier) => `+${code(modifier)}`),
      `+${code(name)}`,
      `-${code(name)}`,
      ...[...modifiers].reverse().map((modifier) => `-${code(modifier)}`),
    ]);
  });

  it('closes the window with Alt+F4 and pastes this computer’s clipboard with Ctrl+V', () => {
    const { board, keys } = chrome();
    board.keydown(key('AltLeft', { alt: true }));
    board.keydown(key('F4', { alt: true }));
    board.keyup(key('F4', { alt: true }));
    board.keyup(key('AltLeft'));
    board.keydown(key('ControlLeft', { ctrl: true }));
    board.keydown(key('KeyV', { ctrl: true }));
    expect(keys()).toEqual(['+56', 'close', '-56', '+29', 'paste']);
  });

  it('leaves a dialog of the page its keys, Ctrl+W and Alt+arrows among them', () => {
    const { board, keys } = chrome();
    const closeTab = key('KeyW', { ctrl: true });
    expect(board.windowShortcut(closeTab)).toBe(false);
    expect(closeTab.prevented).toBe(false);
    expect(board.windowShortcut(key('ArrowLeft', { alt: true }))).toBe(false);
    expect(board.windowShortcut(key('F4', { alt: true }))).toBe(true);
    expect(keys()).toEqual(['close']);
  });
});
