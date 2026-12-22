import { afterEach, describe, expect, it, vi } from 'vitest';
import { caretRows } from './caretRows';

function fieldWith(value: string, start: number, end = start): HTMLTextAreaElement {
  const field = document.createElement('textarea');
  field.value = value;
  document.body.append(field);
  field.setSelectionRange(start, end);
  return field;
}

afterEach(() => {
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

describe('caretRows', () => {
  it('takes the first and last lines from the line breaks around the caret', () => {
    expect(caretRows(fieldWith('', 0))).toEqual({ isFirst: true, isLast: true });
    expect(caretRows(fieldWith('one', 1))).toEqual({ isFirst: true, isLast: true });
    expect(caretRows(fieldWith('one\ntwo\nthree', 2))).toEqual({ isFirst: true, isLast: false });
    expect(caretRows(fieldWith('one\ntwo\nthree', 5))).toEqual({ isFirst: false, isLast: false });
    expect(caretRows(fieldWith('one\ntwo\nthree', 9))).toEqual({ isFirst: false, isLast: true });
    expect(caretRows(fieldWith('one\n', 4))).toEqual({ isFirst: false, isLast: true });
  });

  it('says nothing while text is selected', () => {
    expect(caretRows(fieldWith('one two', 0, 3))).toBeNull();
  });

  it('counts the rows a long line wraps into, as the field lays it out', () => {
    // Where the unseen copy puts each of its marks: here the caret's row is the middle of three.
    const tops: Record<string, number> = { first: 0, caret: 20, last: 40 };
    vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (
      this: HTMLElement,
    ) {
      return tops[this.dataset.mark ?? ''] ?? 0;
    });
    const long = 'word '.repeat(60);
    expect(caretRows(fieldWith(long, 150))).toEqual({ isFirst: false, isLast: false });
    tops.caret = 0;
    expect(caretRows(fieldWith(long, 3))).toEqual({ isFirst: true, isLast: false });
    tops.caret = 40;
    expect(caretRows(fieldWith(long, 290))).toEqual({ isFirst: false, isLast: true });
    expect(document.querySelector('[data-mark]')).toBeNull();
  });
});
