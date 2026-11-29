import { describe, expect, it } from 'vitest';
import { type AnsiLine, ansiPlainText, PLAIN, parseAnsi } from './ansi';

const ESC = '\u001b';

/** Each run as `text` or `text{fg=1,bold}`, a line per entry. */
function shape(lines: readonly AnsiLine[]): string[] {
  return lines.map((line) =>
    line
      .map(({ text, style }) => {
        const marks = [
          style.fg !== null ? `fg=${style.fg}` : '',
          style.bg !== null ? `bg=${style.bg}` : '',
          style.isBold ? 'bold' : '',
          style.isDim ? 'dim' : '',
          style.isItalic ? 'italic' : '',
          style.isUnderline ? 'underline' : '',
        ].filter(Boolean);
        return marks.length > 0 ? `${text}{${marks.join(',')}}` : text;
      })
      .join(''),
  );
}

describe('parseAnsi', () => {
  it('keeps the 16 colours, for text and behind it', () => {
    expect(shape(parseAnsi(`${ESC}[31mred${ESC}[39m plain ${ESC}[42mon green${ESC}[49m`))).toEqual([
      'red{fg=1} plain on green{bg=2}',
    ]);
    expect(shape(parseAnsi(`${ESC}[94mbright${ESC}[0m ${ESC}[107mwhite`))).toEqual([
      'bright{fg=12} white{bg=15}',
    ]);
  });

  it('keeps bold, dim, italic and underline, and each one’s own way out', () => {
    const text = `${ESC}[1mb${ESC}[22m ${ESC}[2md${ESC}[22m ${ESC}[3mi${ESC}[23m ${ESC}[4mu${ESC}[24m`;
    expect(shape(parseAnsi(text))).toEqual(['b{bold} d{dim} i{italic} u{underline}']);
    expect(shape(parseAnsi(`${ESC}[1;2;33mboth${ESC}[22mcolour`))).toEqual([
      'both{fg=3,bold,dim}colour{fg=3}',
    ]);
  });

  it('starts over on a reset, written out or empty', () => {
    expect(shape(parseAnsi(`${ESC}[1;31ma${ESC}[0mb${ESC}[1;32mc${ESC}[md`))).toEqual([
      'a{fg=1,bold}bc{fg=2,bold}d',
    ]);
    expect(shape(parseAnsi(`${ESC}[31ma${ESC}[;1mb`))).toEqual(['a{fg=1}b{bold}']);
  });

  it('reads the first 16 of the 256 colours and lets the others and true colour fall back', () => {
    expect(shape(parseAnsi(`${ESC}[38;5;9ma${ESC}[38;5;200mb${ESC}[48;5;4mc`))).toEqual([
      'a{fg=9}bc{bg=4}',
    ]);
    // The numbers of a true colour are never read as styles of their own (1 = bold, 4 = underline).
    expect(shape(parseAnsi(`${ESC}[38;2;1;4;1mx${ESC}[38:5:2my${ESC}[4:3mz`))).toEqual([
      'xy{fg=2}z{fg=2,underline}',
    ]);
    // A colour with its number missing changes nothing.
    expect(shape(parseAnsi(`${ESC}[38;5ma${ESC}[38;5;mb`))).toEqual(['ab']);
  });

  it('drops every other escape sequence without acting on it', () => {
    const text = [
      `${ESC}[2K${ESC}[1A${ESC}[?25lcursor`,
      `${ESC}]0;window title${ESC}\\${ESC}]8;;https://evil.test${ESC}\\link${ESC}]8;;\u0007`,
      `${ESC}Pq#0;2;0;0;0${ESC}\\${ESC}(B${ESC}=${ESC}7${ESC}8text`,
      // The 8-bit forms: CSI (here an SGR, so read), OSC, a stray ST.
      `\u009b31mc1\u009b0m\u009d2;title\u0007\u009cend`,
      `${ESC}[>4;2m${ESC}[ q${ESC}[31;1$mnot sgr`,
    ].join('\n');
    expect(shape(parseAnsi(text))).toEqual(['cursor', 'link', 'text', 'c1{fg=1}end', 'not sgr']);
  });

  it('ends a broken or unfinished sequence at the line, and keeps the next line', () => {
    expect(shape(parseAnsi(`a${ESC}]8;;never closed\nb`))).toEqual(['a', 'b']);
    expect(shape(parseAnsi(`a${ESC}[31\nb${ESC}`))).toEqual(['a', 'b']);
    expect(shape(parseAnsi(`a${ESC}${ESC}[1mb`))).toEqual(['ab{bold}']);
  });

  it('drops control characters and reads overstrike as the letter written last', () => {
    expect(shape(parseAnsi('a\u0000b\u0007c\u007fd\u0085e\tf'))).toEqual(['abcde\tf']);
    expect(shape(parseAnsi('_\bx b\bb 😀\b!'))).toEqual(['x b !']);
  });

  it('reads a redrawn line at its last state', () => {
    expect(ansiPlainText(parseAnsi('10%\r50%\r100%\ndone\r\n'))).toBe('100%\ndone');
    expect(ansiPlainText(parseAnsi('kept\r'))).toBe('kept');
    expect(shape(parseAnsi(`${ESC}[32m1/2\r${ESC}[1m2/2`))).toEqual(['2/2{fg=2,bold}']);
  });

  it('makes no empty line of the end of the text', () => {
    expect(parseAnsi('')).toEqual([]);
    expect(parseAnsi('a\n')).toHaveLength(1);
    expect(parseAnsi(`a\n${ESC}[0m`)).toHaveLength(1);
    expect(parseAnsi('a\n\nb')).toHaveLength(3);
  });

  it('keeps markup as text', () => {
    const lines = parseAnsi('<img src=x onerror=alert(1)>');
    expect(lines).toEqual([[{ text: '<img src=x onerror=alert(1)>', style: PLAIN }]]);
  });

  it('stays fast on a long run of erasing', () => {
    const text = `${'x'.repeat(30_000)}${'\b'.repeat(30_000)}y`;
    const started = performance.now();
    expect(ansiPlainText(parseAnsi(text))).toBe('y');
    expect(performance.now() - started).toBeLessThan(500);
  });
});
