import { describe, expect, it } from 'vitest';
import { MAX_BODY_CHARS, plainLine, plainParagraphs, quotableLine } from './plainText';

// The same cases as cm_model::plain_text's tests: both ends clean alike.
describe('a plugin’s words as plain text', () => {
  it('drop control characters and what turns text around', () => {
    expect(plainLine('Rain\u0007 at \u001b[31m5\u202epm', 100)).toBe('Rain at [31m5pm');
    expect(plainLine('\u2067evil\u2069\u200f.exe\ufeff', 100)).toBe('evil.exe');
    expect(plainLine('  \t\u3000 \u0007', 100)).toBe('');
  });

  it('join lines into one, or keep them as paragraphs', () => {
    const text = ' First\r\nsecond\u2028\n\n\n\tthird  part \n\n';
    expect(plainLine(text, 100)).toBe('First second third part');
    expect(plainParagraphs(text, 100)).toBe('First\nsecond\n\nthird part');
    expect(plainParagraphs('\n\nalone\u0085', 100)).toBe('alone');
  });

  it('end no quotation they stand in', () => {
    expect(quotableLine('客服」看記錄，不讓「任何人', 100)).toBe('客服看記錄，不讓任何人');
    const marks = 'a”b“c"d『e』f「g」h«i»j″k‶l❝m❞n〝o〞p＂q｢r｣';
    expect(quotableLine(marks, 100)).toBe('abcdefghijklmnopqr');
    expect(quotableLine('O’Brien', 100)).toBe('O’Brien');
    expect(quotableLine(' “Mia”\n「Chen」 ', 100)).toBe('Mia Chen');
    expect(quotableLine('「額度」快用完了', 4)).toBe('額度快…');
    expect(quotableLine('「」', 100)).toBe('');
  });

  it('keep accents and cut towers of marks', () => {
    const vietnamese = 'Vie\u0323\u0302t';
    expect(plainLine(vietnamese, 100)).toBe(vietnamese);
    const hebrew = '\u05e9\u05bc\u05b4\u05c1';
    expect(plainLine(hebrew, 100)).toBe(hebrew);
    const tower = `Z${'\u0301\u0316\u0334'.repeat(20)}a`;
    expect(plainLine(tower, 100)).toBe('Z\u0301\u0316\u0334\u0301a');
    const hidden = `Z${'\u0301\u0007'.repeat(8)}a`;
    expect(plainLine(hidden, 100)).toBe('Z\u0301\u0301\u0301\u0301a');
    expect(plainParagraphs('\u0301\u0302top\n \u0303next', 100)).toBe('top\nnext');
  });

  it('keep emoji sequences whole', () => {
    for (const emoji of ['👩🏽‍💻', '👨‍👩‍👧‍👦', '❤️‍🔥', '1️⃣', '🏴󠁧󠁢󠁳󠁣󠁴󠁿']) {
      expect(plainLine(emoji, 100)).toBe(emoji);
    }
  });

  it('cut by characters and say so', () => {
    expect(plainLine('額度快用完了', 6)).toBe('額度快用完了');
    expect(plainLine('額度快用完了', 4)).toBe('額度快…');
    expect(plainLine('one two three', 5)).toBe('one…');
    expect(Array.from(plainParagraphs('字'.repeat(1200), MAX_BODY_CHARS))).toHaveLength(1000);
    expect(Array.from(plainLine('😀'.repeat(150), 100))).toHaveLength(100);
  });
});
