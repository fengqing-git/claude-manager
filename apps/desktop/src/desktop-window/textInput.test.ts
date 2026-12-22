import { afterEach, describe, expect, it, vi } from 'vitest';
import type { InputMessage } from './protocol';
import { TextInput } from './textInput';

function setup() {
  const field = document.createElement('textarea');
  document.body.append(field);
  const sent: InputMessage[] = [];
  const origins: Record<number, { x: number; y: number }> = {
    1: { x: 0, y: 0 },
    2: { x: 100, y: 40 },
  };
  const text = new TextInput(
    field,
    { input: (event) => sent.push(event) },
    (id) => origins[id] ?? null,
  );
  return { field, sent, text };
}

/** `event` as it happened at `time`. */
function at(event: Event, time: number): Event {
  Object.defineProperty(event, 'timeStamp', { value: time });
  return event;
}

function compose(field: HTMLTextAreaElement, type: string, data: string, time = 0) {
  field.dispatchEvent(at(new CompositionEvent(type, { data }), time));
}

/** What a browser does while composing: the field holds the text, then says so. */
function typeComposition(field: HTMLTextAreaElement, data: string, caret = data.length, time = 0) {
  compose(field, 'compositionupdate', data, time);
  field.value = data;
  field.setSelectionRange(caret, caret);
  const input = { inputType: 'insertCompositionText', data, isComposing: true };
  field.dispatchEvent(at(new InputEvent('input', input), time + 1));
}

afterEach(() => {
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe('TextInput', () => {
  it('sits on the caret of its surface', () => {
    const { field, text } = setup();
    text.update({ type: 'text_input', id: 2, active: true, x: 30, y: 8, width: 2, height: 18 });
    expect(text.isActive).toBe(true);
    expect(field.style.transform).toBe('translate(130px, 48px) scaleX(0.000244140625)');
    expect(field.style.height).toBe('18px');
    expect(field.style.fontSize).toBe('18px');
    text.update({ type: 'text_input', id: 2, active: false, x: 0, y: 0, width: 0, height: 0 });
    expect(text.isActive).toBe(false);
  });

  it('waits for Linux’s caret where the person last pressed, never at the corner', () => {
    const { field, text } = setup();
    text.update({ type: 'text_input', id: 1, active: true, x: 0, y: 0, width: 0, height: 0 });
    expect(field.style.transform).toMatch(
      new RegExp(`^translate\\(${window.innerWidth / 8}px, ${window.innerHeight / 3 - 9}px\\)`),
    );
    text.pressedAt(420, 300);
    expect(field.style.transform).toMatch(/^translate\(420px, 291px\)/);
    expect(field.style.height).toBe('18px');
  });

  it('moves to Linux’s caret when it arrives during a composition, which goes on', () => {
    const { field, sent, text } = setup();
    text.pressedAt(420, 300);
    text.update({ type: 'text_input', id: 1, active: true, x: 0, y: 0, width: 0, height: 0 });
    compose(field, 'compositionstart', '');
    typeComposition(field, 'n');
    text.update({ type: 'text_input', id: 2, active: true, x: 30, y: 8, width: 2, height: 20 });
    expect(field.style.transform).toMatch(/^translate\(130px, 48px\)/);
    expect(field.style.height).toBe('20px');
    typeComposition(field, 'ni');
    compose(field, 'compositionend', '你');
    expect(sent.slice(-3)).toEqual([
      { type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2, time: 0 },
      { type: 'commit', text: '你', time: 0 },
      { type: 'preedit', text: '', cursor_begin: 0, cursor_end: 0, time: 0 },
    ]);
  });

  it('keeps to Linux’s caret once it knows it, whatever is pressed', () => {
    const { field, text } = setup();
    text.update({ type: 'text_input', id: 1, active: true, x: 30, y: 8, width: 2, height: 20 });
    text.pressedAt(420, 300);
    expect(field.style.transform).toMatch(/^translate\(30px, 8px\)/);
  });

  it('sends each step of the composition once, with its caret in UTF-8 bytes and its time', () => {
    vi.useFakeTimers();
    const { field, sent } = setup();
    compose(field, 'compositionstart', '', 100);
    typeComposition(field, 'ni', 2, 100);
    typeComposition(field, '你h', 1, 220);
    compose(field, 'compositionend', '你好', 400);
    expect(sent).toEqual([
      { type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2, time: 100 },
      { type: 'preedit', text: '你h', cursor_begin: 4, cursor_end: 4, time: 220 },
      { type: 'preedit', text: '你h', cursor_begin: 3, cursor_end: 3, time: 220 },
      { type: 'commit', text: '你好', time: 400 },
      { type: 'preedit', text: '', cursor_begin: 0, cursor_end: 0, time: 400 },
    ]);
    vi.runAllTimers();
    expect(field.value).toBe('');
  });

  it('says a step again after another one, and in the next composition', () => {
    const { field, sent } = setup();
    compose(field, 'compositionstart', '');
    for (const [index, text] of ['n', 'ni', 'n'].entries()) {
      typeComposition(field, text, text.length, index * 100);
    }
    compose(field, 'compositionend', '', 300);
    compose(field, 'compositionstart', '');
    typeComposition(field, 'n', 1, 400);
    const steps = sent.map((event) => event.type === 'preedit' && [event.text, event.time]);
    expect(steps).toEqual([
      ['n', 0],
      ['ni', 100],
      ['n', 200],
      ['', 300],
      ['n', 400],
    ]);
  });

  it('sends a selection inside the composition as a byte range', () => {
    const { field, sent } = setup();
    compose(field, 'compositionstart', '');
    compose(field, 'compositionupdate', 'かんじ');
    field.value = 'かんじ';
    field.setSelectionRange(1, 3);
    field.dispatchEvent(
      new InputEvent('input', { inputType: 'insertCompositionText', isComposing: true }),
    );
    expect(sent.at(-1)).toEqual({
      type: 'preedit',
      text: 'かんじ',
      cursor_begin: 3,
      cursor_end: 9,
      time: 0,
    });
  });

  it('reads WebKit’s selection of the whole composition as a caret at its end', () => {
    const { field, sent } = setup();
    compose(field, 'compositionstart', '');
    compose(field, 'compositionupdate', 'ni');
    field.value = 'ni';
    field.setSelectionRange(0, 2);
    field.dispatchEvent(
      new InputEvent('input', { inputType: 'insertCompositionText', isComposing: true }),
    );
    // WebKit inserts the result before compositionend; that is not a new preedit.
    field.value = '你';
    field.dispatchEvent(
      new InputEvent('input', { inputType: 'insertFromComposition', data: '你' }),
    );
    compose(field, 'compositionend', '你');
    expect(sent).toEqual([
      { type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2, time: 0 },
      { type: 'commit', text: '你', time: 0 },
      { type: 'preedit', text: '', cursor_begin: 0, cursor_end: 0, time: 0 },
    ]);
  });

  it('never puts the caret inside a surrogate pair', () => {
    const { field, sent } = setup();
    compose(field, 'compositionstart', '');
    compose(field, 'compositionupdate', 'a😀');
    field.value = 'a😀';
    field.setSelectionRange(2, 2);
    field.dispatchEvent(
      new InputEvent('input', { inputType: 'insertCompositionText', isComposing: true }),
    );
    expect(sent.at(-1)).toMatchObject({ text: 'a😀', cursor_begin: 5, cursor_end: 5 });
  });

  it('ends a cancelled composition without a commit', () => {
    const { field, sent } = setup();
    compose(field, 'compositionstart', '');
    typeComposition(field, 'a');
    compose(field, 'compositionend', '');
    expect(sent.at(-1)).toMatchObject({ text: '', cursor_begin: 0, cursor_end: 0 });
    expect(sent.some((event) => event.type === 'commit')).toBe(false);
  });

  it('commits text typed straight into the field, such as Option+A, and empties it', () => {
    const { field, sent } = setup();
    field.value = 'å';
    field.dispatchEvent(at(new InputEvent('input', { inputType: 'insertText', data: 'å' }), 50));
    expect(sent).toEqual([{ type: 'commit', text: 'å', time: 50 }]);
    expect(field.value).toBe('');
  });

  it('stops taking text when its surface closes', () => {
    const { text } = setup();
    text.update({ type: 'text_input', id: 2, active: true, x: 0, y: 0, width: 1, height: 10 });
    text.forget(2);
    expect(text.isActive).toBe(false);
  });
});
