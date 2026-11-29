import { describe, expect, it } from 'vitest';
import { NumberedLines } from './bridgeLines';

const bytes = (text: string) => new TextEncoder().encode(text);

describe('numbering the bridge’s lines', () => {
  it('numbers whole lines from 1, across chunks that cut them anywhere', () => {
    const lines = new NumberedLines();
    expect(lines.push(bytes('{"a":1}\n{"b"'))).toEqual([{ seq: 1, line: '{"a":1}' }]);
    expect(lines.push(bytes(':2}\n\n'))).toEqual([
      { seq: 2, line: '{"b":2}' },
      { seq: 3, line: '' },
    ]);
  });

  it('carries on from where a replay starts', () => {
    const lines = new NumberedLines(41);
    expect(lines.push(bytes('x\n'))).toEqual([{ seq: 42, line: 'x' }]);
  });

  it('keeps a character cut between chunks whole', () => {
    const lines = new NumberedLines();
    const word = bytes('對話\n');
    expect(lines.push(word.slice(0, 2))).toEqual([]);
    expect(lines.push(word.slice(2))).toEqual([{ seq: 1, line: '對話' }]);
  });

  it('gives a line too long to keep its number all the same', () => {
    const lines = new NumberedLines(0, 8);
    expect(lines.push(bytes('0123456789'))).toEqual([]);
    expect(lines.push(bytes('abc\nok\n'))).toEqual([
      { seq: 1, line: null },
      { seq: 2, line: 'ok' },
    ]);
    expect(lines.push(bytes('also too long\nfine\n'))).toEqual([
      { seq: 3, line: null },
      { seq: 4, line: 'fine' },
    ]);
  });
});
