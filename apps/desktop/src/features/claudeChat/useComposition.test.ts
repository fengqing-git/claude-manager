import { describe, expect, it } from 'vitest';
import { draftAfter, shownWhileComposing } from './useComposition';

describe('a field with letters of an input method in it', () => {
  it('keeps its own text while the draft differs only ahead of it', () => {
    expect(shownWhileComposing('ni', 'ni')).toBe('ni');
    expect(shownWhileComposing('ni', 'came back\nni')).toBe('ni');
    expect(shownWhileComposing('gone\nni', 'ni')).toBe('gone\nni');
    expect(shownWhileComposing('', 'came back')).toBe('');
  });

  it('shows a draft that was emptied or replaced', () => {
    expect(shownWhileComposing('ni', '')).toBe('');
    expect(shownWhileComposing('ni', '/compact ')).toBe('/compact ');
    expect(shownWhileComposing('a ni b', 'a ni @src/ b')).toBe('a ni @src/ b');
  });
});

describe('the draft as such a field changes', () => {
  it('is what the field holds while nothing else changed it', () => {
    expect(draftAfter('', '', 'n')).toBe('n');
    expect(draftAfter('a ni b', 'a ni b', 'a 你 b')).toBe('a 你 b');
  });

  it('keeps what came back ahead of the word chosen', () => {
    expect(draftAfter('a ni b', 'came back\na ni b', 'a 你 b')).toBe('came back\na 你 b');
    // WebKit takes the letters away before it puts the word in their place.
    const between = draftAfter('ni', 'came back\nni', '');
    expect(draftAfter('', between, '你')).toBe('came back\n你');
  });

  it('does without what left it, unless that was typed over', () => {
    expect(draftAfter('gone\nni', 'ni', 'gone\n你')).toBe('你');
    expect(draftAfter('gone\nni', 'ni', 'n')).toBe('n');
  });
});
