import type { DesktopApp } from '@/ipc/types';
import { isModifierCode, isNumpadCode, LINUX_KEY, linuxKeyCode } from './keymap';
import type { InputMessage, Platform, WindowCommand } from './protocol';

export interface KeyboardSink {
  input(event: InputMessage): void;
  paste(isPlain: boolean): void;
  command(command: WindowCommand): void;
}

export type KeyLike = Pick<
  KeyboardEvent,
  | 'code'
  | 'key'
  | 'repeat'
  | 'isComposing'
  | 'keyCode'
  | 'metaKey'
  | 'ctrlKey'
  | 'altKey'
  | 'shiftKey'
  | 'getModifierState'
  | 'preventDefault'
>;

/** A browser's ⌘[ and ⌘], which Linux's Chrome knows as Alt with an arrow. */
type History = 'back' | 'forward';
const HISTORY_KEYS: Readonly<Record<History, number>> = {
  back: LINUX_KEY.arrowLeft,
  forward: LINUX_KEY.arrowRight,
};

/** With Option on a Mac, these move by a word. */
const WORD_MOVES: readonly string[] = ['ArrowLeft', 'ArrowRight'];

/** A modifier as a key event's flag tells it, and its keys; the first stands in for the rest. */
interface Modifier {
  readonly flag: 'shiftKey' | 'ctrlKey' | 'altKey' | 'metaKey';
  readonly codes: readonly [string, ...string[]];
}

const SHIFT: Modifier = { flag: 'shiftKey', codes: ['ShiftLeft', 'ShiftRight'] };
const CONTROL: Modifier = { flag: 'ctrlKey', codes: ['ControlLeft', 'ControlRight'] };
const ALT: Modifier = { flag: 'altKey', codes: ['AltLeft', 'AltRight'] };
const COMMAND: Modifier = {
  flag: 'metaKey',
  codes: ['MetaLeft', 'MetaRight', 'OSLeft', 'OSRight'],
};
/** ⌘ is Linux's Ctrl on a Mac; the Windows key, Linux's Super, is sent only as it comes. */
const MODIFIERS: Readonly<Record<Platform, readonly Modifier[]>> = {
  macos: [SHIFT, CONTROL, ALT, COMMAND],
  windows: [SHIFT, CONTROL, ALT],
};
const COMMAND_KEYS: ReadonlySet<string> = new Set(COMMAND.codes);
const OPTION_KEYS: ReadonlySet<string> = new Set(ALT.codes);

/** Left to the system on a Mac: hide, hide others, next window, full screen. */
const MAC_SYSTEM: ReadonlySet<string> = new Set([
  '⌘KeyH',
  '⌥⌘KeyH',
  '⌘Backquote',
  '⇧⌘Backquote',
  '⌃⌘KeyF',
]);

/**
 * Turns this computer's key events into Linux key presses (US layout) and the window's own
 * shortcuts. Linux repeats held keys itself, so repeats are not sent; every key sent as pressed
 * is released once, even when its keyup never comes.
 */
export class Keyboard {
  /** Physical keys sent as pressed, by `code`, with the Linux key each one holds. */
  private readonly held = new Map<string, number>();
  /** How many physical keys hold each Linux key: ⌘ and Control are both Linux's Ctrl. */
  private readonly holders = new Map<number, number>();
  /** Option keys that are down but not yet sent: they type characters on a Mac. */
  private readonly option = new Set<string>();
  private capsLock = false;
  private numLock = false;

  constructor(
    private readonly platform: Platform,
    private readonly sink: KeyboardSink,
    /** Whether Linux has a text field that takes composed text, which the IME then feeds. */
    private readonly isTextActive: () => boolean,
    /**
     * Chrome's windows on a Mac keep a browser's own shortcuts. On Windows they are Linux's
     * Chrome's already: Ctrl and Alt reach it as they are, Alt+F4 and Ctrl+V aside.
     */
    private readonly app: DesktopApp = 'claude',
  ) {}

  keydown(event: KeyLike): void {
    const isMac = this.platform === 'macos';
    // ⌘ shortcuts are never the input method's, even mid-composition: unprevented, the app's
    // own menu would take them (⌘W, ⌘Q).
    const isCommand = isMac && event.metaKey;
    if (!isCommand && isInputMethods(event)) return;
    if (this.isComposedText(event)) return;
    if (isMac && MAC_SYSTEM.has(chord(event))) return;
    event.preventDefault();

    const shortcut = this.shortcut(event);
    if (shortcut) {
      if (!event.repeat) {
        if (shortcut === 'paste') this.paste(event.shiftKey);
        else if (shortcut === 'back' || shortcut === 'forward') this.history(shortcut);
        else this.sink.command(shortcut);
      }
      return;
    }

    const { code } = event;
    if (code === 'CapsLock' || (code === 'NumLock' && !isMac)) {
      this.syncLocks(event, code);
      return;
    }
    const linux = linuxKeyCode(code, this.platform);
    if (linux === null) return;
    // macOS sends no keyup for a key released while ⌘ is down: those keys are tapped, and
    // the system's own repeats tap them again.
    const isTap = isMac && event.metaKey && !isModifierCode(code);
    if (event.repeat) {
      if (isTap && !this.held.has(code)) this.tap(linux);
      return;
    }
    this.releaseStaleModifiers(event);
    this.pressMissingModifiers(event, code);
    if (isMac && OPTION_KEYS.has(code)) {
      this.option.add(code);
      return;
    }
    if (isMac && COMMAND_KEYS.has(code)) this.releaseKeysWhileCommand();
    this.syncLocks(event, code);
    if (!isModifierCode(code)) this.sendOption(this.isWordMove(event));
    if (isTap) this.tap(linux);
    else this.press(code, linux);
  }

  keyup(event: KeyLike): void {
    if (!event.isComposing) event.preventDefault();
    const { code } = event;
    if (code === 'CapsLock' || code === 'NumLock') {
      this.syncLocks(event, code);
      return;
    }
    this.option.delete(code);
    this.release(code);
    this.endWordMove();
    this.releaseStaleModifiers(event);
  }

  /**
   * While the page shows a dialog of its own, only the window's shortcuts (close, minimize,
   * quit) are taken from the keyboard; every other key, ⌘V included, is the dialog's. True when
   * the key was one of them.
   */
  windowShortcut(event: KeyLike): boolean {
    // ⌘W is Chrome's tab to close, not the dialog's way out: unprevented, the app's menu would
    // close the window with every tab in it.
    if (this.isCloseTab(event)) {
      event.preventDefault();
      return true;
    }
    const shortcut = this.shortcut(event);
    if (shortcut === null || shortcut === 'paste') return false;
    if (shortcut === 'back' || shortcut === 'forward') return false;
    event.preventDefault();
    if (!event.repeat) this.sink.command(shortcut);
    return true;
  }

  /** Lets go of everything sent as pressed, as when the window loses focus. */
  releaseAll(): void {
    for (const code of [...this.held.keys()]) this.release(code);
    this.option.clear();
  }

  /**
   * Pastes the newest copy, this computer's or Linux's own, or its text alone (⇧⌘V). The shell
   * types its own Ctrl+V, so the modifiers held now are let go around it and pressed again after.
   */
  paste(isPlain = false): void {
    const pressed = [...this.holders.keys()];
    for (const code of pressed) this.sink.input({ type: 'key', code, pressed: false });
    this.sink.paste(isPlain);
    for (const code of pressed) this.sink.input({ type: 'key', code, pressed: true });
  }

  /**
   * Types Alt with an arrow. The modifiers held now, ⌘ as Linux's Ctrl among them, are let go
   * around it and pressed again after.
   */
  private history(to: History): void {
    const pressed = [...this.holders.keys()];
    for (const code of pressed) this.sink.input({ type: 'key', code, pressed: false });
    this.sink.input({ type: 'key', code: LINUX_KEY.leftAlt, pressed: true });
    this.sink.input({ type: 'key', code: HISTORY_KEYS[to], pressed: true });
    this.sink.input({ type: 'key', code: HISTORY_KEYS[to], pressed: false });
    this.sink.input({ type: 'key', code: LINUX_KEY.leftAlt, pressed: false });
    for (const code of pressed) this.sink.input({ type: 'key', code, pressed: true });
  }

  /** ⌘W in a Chrome window on a Mac, which goes to Linux as Ctrl+W. */
  private isCloseTab(event: KeyLike): boolean {
    return (
      this.app === 'chrome' &&
      this.platform === 'macos' &&
      event.code === 'KeyW' &&
      event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.shiftKey
    );
  }

  /**
   * ⌥← or ⌥→ in a Chrome window on a Mac, with ⇧ or without: by a word, which Linux knows as
   * Ctrl with the arrow. Its Alt with one leaves the page.
   */
  private isWordMove(event: KeyLike): boolean {
    return (
      this.app === 'chrome' &&
      this.platform === 'macos' &&
      event.altKey &&
      !event.metaKey &&
      !event.ctrlKey &&
      WORD_MOVES.includes(event.code)
    );
  }

  /** Characters typed with Option on a Mac, and dead keys, go through the text field. */
  private isComposedText(event: KeyLike): boolean {
    if (!this.isTextActive()) return false;
    if (event.key === 'Dead') return true;
    return (
      this.platform === 'macos' &&
      event.altKey &&
      !event.metaKey &&
      !event.ctrlKey &&
      isCharacter(event.key)
    );
  }

  private shortcut(event: KeyLike): 'paste' | History | WindowCommand | null {
    const { code } = event;
    if (this.platform === 'macos') {
      if (!event.metaKey || event.ctrlKey || event.altKey) return null;
      if (code === 'KeyV') return 'paste';
      if (event.shiftKey) return null;
      if (this.app === 'chrome') {
        if (code === 'BracketLeft') return 'back';
        if (code === 'BracketRight') return 'forward';
      }
      // In Chrome ⌘W goes on to Linux and closes the tab; ⇧⌘W and the red button the window.
      if (code === 'KeyW') return this.app === 'chrome' ? null : 'close';
      if (code === 'KeyM') return 'minimize';
      if (code === 'KeyQ') return 'quit';
      return null;
    }
    if (event.ctrlKey && !event.altKey && !event.metaKey && code === 'KeyV') return 'paste';
    if (event.altKey && !event.ctrlKey && !event.metaKey && code === 'F4') return 'close';
    return null;
  }

  private press(code: string, linux: number): void {
    if (this.held.has(code)) return;
    this.held.set(code, linux);
    const holders = this.holders.get(linux) ?? 0;
    this.holders.set(linux, holders + 1);
    if (holders === 0) this.sink.input({ type: 'key', code: linux, pressed: true });
  }

  private release(code: string): void {
    const linux = this.held.get(code);
    if (linux === undefined) return;
    this.held.delete(code);
    const holders = this.holders.get(linux) ?? 0;
    if (holders > 1) {
      this.holders.set(linux, holders - 1);
      return;
    }
    this.holders.delete(linux);
    this.sink.input({ type: 'key', code: linux, pressed: false });
  }

  private tap(linux: number): void {
    if (this.holders.has(linux)) return;
    this.sink.input({ type: 'key', code: linux, pressed: true });
    this.sink.input({ type: 'key', code: linux, pressed: false });
  }

  /** Presses the Option keys that are down: Linux's Alt, or its Ctrl for a move by a word. */
  private sendOption(isWordMove: boolean): void {
    if (this.platform !== 'macos') return;
    for (const code of OPTION_KEYS) {
      if (!this.option.has(code) && !this.held.has(code)) continue;
      const linux = isWordMove ? LINUX_KEY.leftCtrl : linuxKeyCode(code, this.platform);
      if (linux === null || this.held.get(code) === linux) continue;
      this.release(code);
      this.press(code, linux);
    }
    this.option.clear();
  }

  /**
   * With the arrow up, Option waits for its next key again: Linux's Ctrl left down would make a
   * scroll zoom the page and a click open a tab.
   */
  private endWordMove(): void {
    if (WORD_MOVES.some((arrow) => this.held.has(arrow))) return;
    for (const code of OPTION_KEYS) {
      if (this.held.get(code) !== LINUX_KEY.leftCtrl) continue;
      this.release(code);
      this.option.add(code);
    }
  }

  private releaseKeysWhileCommand(): void {
    for (const code of [...this.held.keys()]) if (!isModifierCode(code)) this.release(code);
  }

  /** Lets go of the modifiers the event has up, whose keyup an input method may have kept. */
  private releaseStaleModifiers(event: KeyLike): void {
    for (const { flag, codes } of MODIFIERS[this.platform]) {
      if (event[flag]) continue;
      for (const code of codes) {
        this.option.delete(code);
        this.release(code);
      }
    }
  }

  /**
   * Presses the modifiers the event has down whose keydown an input method kept to itself, as
   * their own keydown would: Option on a Mac waits for the key it goes with. The modifier of
   * `code` itself is left to its own keydown.
   */
  private pressMissingModifiers(event: KeyLike, code: string): void {
    const isMac = this.platform === 'macos';
    for (const { flag, codes } of MODIFIERS[this.platform]) {
      if (!event[flag] || codes.includes(code)) continue;
      if (codes.some((held) => this.held.has(held) || this.option.has(held))) continue;
      const [stand] = codes;
      if (isMac && OPTION_KEYS.has(stand)) {
        this.option.add(stand);
        continue;
      }
      const linux = linuxKeyCode(stand, this.platform);
      if (linux === null) continue;
      if (isMac && COMMAND_KEYS.has(stand)) this.releaseKeysWhileCommand();
      this.press(stand, linux);
    }
  }

  /** Brings Linux's Caps Lock, and Num Lock for the keypad, to this computer's state. */
  private syncLocks(event: KeyLike, code: string): void {
    const caps = event.getModifierState('CapsLock');
    if (caps !== this.capsLock && (code === 'CapsLock' || /^Key[A-Z]$/.test(code))) {
      this.capsLock = caps;
      this.tap(LINUX_KEY.capsLock);
    }
    if (code !== 'NumLock' && !isNumpadCode(code)) return;
    // A Mac keypad always types digits.
    const num = this.platform === 'macos' || event.getModifierState('NumLock');
    if (num !== this.numLock) {
      this.numLock = num;
      this.tap(LINUX_KEY.numLock);
    }
  }
}

/**
 * Keys the input method composes with or takes for itself (keyCode 229). Outside a composition
 * a modifier it marks so is still the person's: Sogou Pinyin marks Shift so after a commit.
 */
function isInputMethods(event: KeyLike): boolean {
  if (event.isComposing) return true;
  return event.keyCode === 229 && !isModifierCode(event.code);
}

function chord(event: KeyLike): string {
  return `${event.shiftKey ? '⇧' : ''}${event.ctrlKey ? '⌃' : ''}${event.altKey ? '⌥' : ''}${
    event.metaKey ? '⌘' : ''
  }${event.code}`;
}

/** One printable character, such as Option+A's å. */
function isCharacter(key: string): boolean {
  const characters = [...key];
  return (
    characters.length === 1 && (characters[0]?.codePointAt(0) ?? 0) >= 0x20 && key !== '\u007f'
  );
}
