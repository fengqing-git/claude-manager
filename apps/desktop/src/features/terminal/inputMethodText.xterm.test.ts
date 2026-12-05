import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { TerminalSession } from '@/ipc/client';
import { pretendPlatform } from '@/test/fixtures';
import { SHIFT_ENTER_SEQUENCE } from './keyboard';
import { entries } from './terminalEntries';
import { disposeTerminal, mountTerminal } from './terminalRegistry';

// Events come in the order WKWebView on macOS gives them: text an input method inserts without
// composing arrives before the keydown (229) of its own key.

const TAB = 'tab-input-method';
const IME = 229;

/** Lets what xterm put off to the next turn run, as between two keys of a person typing. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

/** A real terminal from the app's registry, WebKit's events for it, and what its program gets. */
function open({ screenReader = false } = {}) {
  const container = document.createElement('div');
  document.body.append(container);
  mountTerminal(TAB, container, { fontSize: 13, theme: {}, screenReader });
  const entry = entries.get(TAB);
  const textarea = entry?.terminal.textarea;
  if (!entry || !textarea) throw new Error('the terminal did not open');
  const sent: string[] = [];
  entry.session = {
    write: (data) => sent.push(String(data)),
    resize: () => {},
    ack: () => {},
    close: () => {},
  } as Partial<TerminalSession> as TerminalSession;

  const key = (type: string, name: string, keyCode: number, init: KeyboardEventInit = {}) => {
    const charCode = type === 'keypress' ? name.charCodeAt(0) : 0;
    const event = { key: name, keyCode, charCode, bubbles: true, cancelable: true, ...init };
    return textarea.dispatchEvent(new KeyboardEvent(type, event));
  };
  const input = (inputType: string, data: string) => {
    const event = { inputType, data, bubbles: true, composed: true };
    textarea.dispatchEvent(new InputEvent('input', event));
  };
  const insert = (text: string) => {
    textarea.value += text;
    input('insertText', text);
  };
  /** A key the input method answers with `text`, left down. */
  const imeDown = (text: string, name: string) => {
    insert(text);
    key('keydown', name, IME);
  };
  const imeKey = (text: string, name: string, keyCode: number) => {
    imeDown(text, name);
    key('keyup', name, keyCode);
  };
  /** A key the input method passes on: keypress and input follow only an unhandled keydown. */
  const plainKey = (name: string, keyCode: number, init: KeyboardEventInit = {}) => {
    if (key('keydown', name, keyCode, init) && key('keypress', name, keyCode, init)) insert(name);
    key('keyup', name, keyCode, init);
  };
  const withShift = (type: () => void) => {
    key('keydown', 'Shift', 16, { shiftKey: true });
    type();
    key('keyup', 'Shift', 16);
  };
  /** Composes `steps` as pinyin does; the returned function commits `text`. */
  const compose = (steps: string[]) => {
    const before = textarea.value;
    textarea.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    for (const step of steps) {
      textarea.dispatchEvent(new CompositionEvent('compositionupdate', { data: step }));
      textarea.value = before + step;
      input('insertCompositionText', step);
      key('keydown', step.slice(-1), IME);
      key('keyup', step.slice(-1), step.toUpperCase().charCodeAt(step.length - 1));
    }
    return (text: string) => {
      textarea.value = before;
      input('deleteCompositionText', '');
      textarea.value = before + text;
      input('insertFromComposition', text);
      const end = new CompositionEvent('compositionend', { data: text, bubbles: true });
      textarea.dispatchEvent(end);
    };
  };
  return { sent, textarea, key, input, insert, imeDown, imeKey, plainKey, withShift, compose };
}

describe('input method text in the terminal on macOS', () => {
  beforeEach(() => pretendPlatform('mac'));

  afterEach(() => {
    disposeTerminal(TAB);
    document.body.replaceChildren();
  });

  it('types punctuation that takes Shift', async () => {
    const { sent, imeKey, withShift } = open();
    for (const [mark, name, keyCode] of [
      ['：', ':', 186],
      ['？', '?', 191],
      ['（', '(', 57],
      ['《', '<', 188],
      ['“', '"', 222],
      ['！', '!', 49],
    ] as const) {
      withShift(() => imeKey(mark, name, keyCode));
      await settle();
    }
    expect(sent).toEqual(['：', '？', '（', '《', '“', '！']);
  });

  it('types punctuation without Shift once', async () => {
    const { sent, imeKey } = open();
    imeKey('，', ',', 188);
    await settle();
    imeKey('。', '.', 190);
    await settle();
    expect(sent).toEqual(['，', '。']);
  });

  it('types a second mark while the first key is still down', async () => {
    const { sent, key, imeDown } = open();
    imeDown('，', ',');
    await settle();
    imeDown('。', '.');
    key('keyup', ',', 188);
    key('keyup', '.', 190);
    await settle();
    expect(sent).toEqual(['，', '。']);
  });

  it('types it once when it comes before xterm has read for the key before it', async () => {
    const { sent, key, imeDown } = open();
    imeDown('，', ',');
    key('keyup', ',', 188);
    imeDown('。', '.');
    key('keyup', '.', 190);
    await settle();
    expect(sent).toEqual(['，', '。']);
  });

  it('types with a screen reader on, input method or not', async () => {
    const { sent, imeKey, plainKey, withShift } = open({ screenReader: true });
    withShift(() => imeKey('：', ':', 186));
    await settle();
    plainKey('a', 65);
    plainKey(';', 186);
    withShift(() => plainKey('A', 65, { shiftKey: true }));
    await settle();
    expect(sent).toEqual(['：', 'a', ';', 'A']);
  });

  it('types English once', async () => {
    const { sent, plainKey, withShift } = open();
    plainKey('a', 65);
    plainKey(';', 186);
    withShift(() => plainKey(':', 186, { shiftKey: true }));
    withShift(() => plainKey('A', 65, { shiftKey: true }));
    withShift(() => plainKey('!', 49, { shiftKey: true }));
    plainKey(' ', 32);
    await settle();
    expect(sent).toEqual(['a', ';', ':', 'A', '!', ' ']);
  });

  it('leaves a composition to xterm', async () => {
    const { sent, key, compose } = open();
    const commit = compose(['n', 'ni', 'ni h', 'ni ha', 'ni hao']);
    commit('你好');
    key('keydown', ' ', IME);
    key('keyup', ' ', 32);
    await settle();
    expect(sent).toEqual(['你好']);
  });

  it('types a mark that commits a composition once', async () => {
    const { sent, key, insert, compose, withShift } = open();
    compose(['n', 'ni'])('你');
    insert('。');
    key('keydown', '.', IME);
    key('keyup', '.', 190);
    await settle();
    withShift(() => {
      compose(['h', 'ha'])('哈');
      insert('：');
      key('keydown', ':', IME);
      key('keyup', ':', 186);
    });
    await settle();
    expect(sent).toEqual(['你。', '哈：']);
  });

  it('pastes once, and keeps shortcuts as they were', async () => {
    const { sent, textarea, key, input } = open();
    const paste = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', {
      value: { items: [], types: ['text/plain'], getData: () => '粘贴：' },
    });
    key('keydown', 'v', 86, { metaKey: true });
    textarea.dispatchEvent(paste);
    // The webview then puts the text in the textarea itself.
    textarea.value += '粘贴：';
    input('insertFromPaste', '粘贴：');
    key('keyup', 'v', 86);
    key('keydown', 'c', 67, { ctrlKey: true });
    key('keyup', 'c', 67);
    key('keydown', 'Enter', 13, { shiftKey: true });
    key('keyup', 'Enter', 13);
    await settle();
    expect(sent).toEqual(['粘贴：', '\x03', SHIFT_ENTER_SEQUENCE]);
  });
});

describe('input method text in the terminal on Windows', () => {
  afterEach(() => {
    disposeTerminal(TAB);
    document.body.replaceChildren();
  });

  it('leaves WebView2’s order, the keydown first, to xterm', async () => {
    pretendPlatform('windows');
    const { sent, key, insert, withShift } = open();
    withShift(() => {
      key('keydown', 'Process', IME);
      insert('：');
      key('keyup', ':', 186);
    });
    await settle();
    expect(sent).toEqual(['：']);
  });
});
