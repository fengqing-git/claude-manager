import { describe, expect, it } from 'vitest';
import { withHalfWidthStart } from './halfWidth';

describe('withHalfWidthStart', () => {
  it('turns the `／` the text starts with, and the `＠` a word starts with', () => {
    expect(withHalfWidthStart('／', 1)).toBe('/');
    expect(withHalfWidthStart('／compact', 8)).toBe('/compact');
    expect(withHalfWidthStart('＠', 1)).toBe('@');
    expect(withHalfWidthStart('看　＠src 好嗎', 6)).toBe('看　@src 好嗎');
  });

  it('leaves them anywhere else, and `、` everywhere', () => {
    for (const text of ['、', '看＠src', 'a／b', '看 ／compact']) {
      expect(withHalfWidthStart(text, text.length)).toBe(text);
    }
  });

  it('leaves the words the caret is not in', () => {
    const pasted = '＠leah said ／';
    expect(withHalfWidthStart(pasted, pasted.length)).toBe(pasted);
    expect(withHalfWidthStart('＠leah', 0)).toBe('＠leah');
    expect(withHalfWidthStart('', 0)).toBe('');
  });
});
