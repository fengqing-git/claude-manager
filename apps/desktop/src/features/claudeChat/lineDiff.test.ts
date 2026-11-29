import { describe, expect, it } from 'vitest';
import { diffStats, lineDiff } from './lineDiff';

describe('lineDiff', () => {
  it('keeps what did not change and marks the rest', () => {
    const lines = lineDiff('a\nb\nc\n', 'a\nx\nc\n');
    expect(lines.map((line) => `${line.kind}:${line.text}`)).toEqual([
      'same:a',
      'del:b',
      'add:x',
      'same:c',
    ]);
    expect(diffStats(lines)).toEqual({ added: 1, removed: 1 });
  });

  it('numbers each line on its own side', () => {
    const lines = lineDiff('a\nb', 'z\na\nb');
    expect(lines.map((line) => line.number)).toEqual([1, 2, 3]);
    const removed = lineDiff('a\nb\nc', 'a\nc');
    expect(removed.find((line) => line.kind === 'del')?.number).toBe(2);
  });

  it('treats new content as all added', () => {
    expect(diffStats(lineDiff('', 'one\ntwo\n'))).toEqual({ added: 2, removed: 0 });
  });

  it('stays fast on a change too large to align', () => {
    const before = Array.from({ length: 2000 }, (_, index) => `old ${index}`).join('\n');
    const after = Array.from({ length: 2000 }, (_, index) => `new ${index}`).join('\n');
    expect(diffStats(lineDiff(before, after))).toEqual({ added: 2000, removed: 2000 });
  });
});
