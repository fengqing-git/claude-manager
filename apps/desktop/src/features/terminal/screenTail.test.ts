import { describe, expect, it } from 'vitest';
import { screenTail } from './screenTail';

describe('screenTail', () => {
  it('ends at the last row of text, not at the bottom of the screen', () => {
    const screen = ['banner', '', 'box', 'footer', ...Array<string>(30).fill('')];
    expect(screenTail(screen, 2)).toBe('box\nfooter');
  });

  it('reads the bottom rows of a full screen', () => {
    expect(screenTail(['a', 'b', 'c'], 2)).toBe('b\nc');
  });

  it('treats rows of spaces as blank and keeps blank rows inside the text', () => {
    expect(screenTail(['a', '', 'b', '   ', ''], 3)).toBe('a\n\nb');
  });

  it('is empty for an empty screen', () => {
    expect(screenTail(['', '  '], 6)).toBe('');
    expect(screenTail([], 6)).toBe('');
  });
});
