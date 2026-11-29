// What a command wrote, as lines of styled text. Only SGR (colours and type styles) is read; every
// other escape sequence and control character is dropped without being acted on.

export interface AnsiStyle {
  /** One of the terminal's 16 colours (8 and up are the bright ones); null is the default. */
  fg: number | null;
  bg: number | null;
  isBold: boolean;
  isDim: boolean;
  isItalic: boolean;
  isUnderline: boolean;
}

export interface AnsiRun {
  text: string;
  style: AnsiStyle;
}

export type AnsiLine = readonly AnsiRun[];

export const PLAIN: AnsiStyle = Object.freeze({
  fg: null,
  bg: null,
  isBold: false,
  isDim: false,
  isItalic: false,
  isUnderline: false,
});

const ESC = 0x1b;
const BEL = 0x07;
const BACKSPACE = 0x08;
const TAB = 0x09;
const LF = 0x0a;
const CR = 0x0d;
const DEL = 0x7f;
const C1_CSI = 0x9b;
const C1_ST = 0x9c;
const C1_OSC = 0x9d;
/** DCS, SOS, PM and APC: strings that run to a terminator, in both their 7-bit and 8-bit forms. */
const STRING_INTRODUCERS = new Set([0x50, 0x58, 0x5e, 0x5f]);
const C1_STRINGS = new Set([0x90, 0x98, 0x9e, 0x9f]);

function isOrdinary(code: number): boolean {
  return code === TAB || (code >= 0x20 && code !== DEL && (code < 0x80 || code > 0x9f));
}

function withoutLastCharacter(text: string): string {
  const low = text.charCodeAt(text.length - 1);
  const high = text.charCodeAt(text.length - 2);
  const isPair = low >= 0xdc00 && low <= 0xdfff && high >= 0xd800 && high <= 0xdbff;
  return text.slice(0, isPair ? -2 : -1);
}

function isSame(a: AnsiStyle, b: AnsiStyle): boolean {
  return (
    a.fg === b.fg &&
    a.bg === b.bg &&
    a.isBold === b.isBold &&
    a.isDim === b.isDim &&
    a.isItalic === b.isItalic &&
    a.isUnderline === b.isUnderline
  );
}

/** An empty parameter means 0; anything but digits is no number at all. */
function toNumber(text: string | undefined): number {
  if (text === undefined || text === '') return 0;
  return /^\d{1,6}$/.test(text) ? Number(text) : Number.NaN;
}

/**
 * `38;5;n` names one of 256 colours: only the first 16 are the terminal's own, the rest fall back
 * to the default. Undefined when the number is missing, so nothing changes.
 */
function indexed(text: string | undefined): number | null | undefined {
  if (text === undefined || text === '') return undefined;
  const value = toNumber(text);
  if (Number.isNaN(value)) return undefined;
  return value <= 15 ? value : null;
}

/** The style after one SGR sequence, from its parameter bytes (digits, `;` and `:`). */
export function applySgr(style: AnsiStyle, params: string): AnsiStyle {
  const next = { ...style };
  const list = params.split(';');
  for (let index = 0; index < list.length; index += 1) {
    const parts = (list[index] ?? '').split(':');
    const code = toNumber(parts[0]);
    if (Number.isNaN(code)) continue;
    if (parts.length > 1) {
      // Colon form: `38:5:n`, `38:2::r:g:b`, `4:3` (a curly underline).
      if (code === 4) next.isUnderline = toNumber(parts[1]) !== 0;
      if ((code === 38 || code === 48) && toNumber(parts[1]) === 5) {
        const colour = indexed(parts[2]);
        if (colour !== undefined) next[code === 38 ? 'fg' : 'bg'] = colour;
      }
      continue;
    }
    if (code === 38 || code === 48 || code === 58) {
      const kind = list[index + 1] === undefined ? Number.NaN : toNumber(list[index + 1]);
      if (kind === 5) {
        const colour = indexed(list[index + 2]);
        if (code !== 58 && colour !== undefined) next[code === 38 ? 'fg' : 'bg'] = colour;
        index += 2;
      } else if (kind === 2) {
        index += 4;
      } else {
        break;
      }
      continue;
    }
    if (code === 0) Object.assign(next, PLAIN);
    else if (code === 1) next.isBold = true;
    else if (code === 2) next.isDim = true;
    else if (code === 3) next.isItalic = true;
    else if (code === 4) next.isUnderline = true;
    else if (code === 22) {
      next.isBold = false;
      next.isDim = false;
    } else if (code === 23) next.isItalic = false;
    else if (code === 24) next.isUnderline = false;
    else if (code >= 30 && code <= 37) next.fg = code - 30;
    else if (code === 39) next.fg = null;
    else if (code >= 40 && code <= 47) next.bg = code - 40;
    else if (code === 49) next.bg = null;
    else if (code >= 90 && code <= 97) next.fg = code - 90 + 8;
    else if (code >= 100 && code <= 107) next.bg = code - 100 + 8;
  }
  return isSame(next, style) ? style : next;
}

/** Where a control sequence ends: the index after its final byte, and what it was. */
type Sequence = { end: number; sgr: string | null };

function readCsi(text: string, from: number): Sequence {
  let at = from;
  while (at < text.length && text.charCodeAt(at) >= 0x30 && text.charCodeAt(at) <= 0x3f) at += 1;
  const params = text.slice(from, at);
  const middle = at;
  while (at < text.length && text.charCodeAt(at) >= 0x20 && text.charCodeAt(at) <= 0x2f) at += 1;
  const final = text.charCodeAt(at);
  // Broken off by something that cannot belong to it: drop what was read, keep what follows.
  if (!(final >= 0x40 && final <= 0x7e)) return { end: at, sgr: null };
  const isSgr = final === 0x6d && at === middle && /^[\d;:]*$/.test(params);
  return { end: at + 1, sgr: isSgr ? params : null };
}

/** OSC, DCS and the like run to BEL or ST. One left open ends at the line, never past it. */
function readString(text: string, from: number, acceptsBell: boolean): number {
  for (let at = from; at < text.length; at += 1) {
    const code = text.charCodeAt(at);
    if (code === LF) return at;
    if (code === C1_ST || (acceptsBell && code === BEL)) return at + 1;
    if (code === ESC && text.charCodeAt(at + 1) === 0x5c) return at + 2;
  }
  return text.length;
}

function readEscape(text: string, at: number): Sequence {
  const next = text.charCodeAt(at + 1);
  if (next === 0x5b) return readCsi(text, at + 2);
  if (next === 0x5d) return { end: readString(text, at + 2, true), sgr: null };
  if (STRING_INTRODUCERS.has(next)) return { end: readString(text, at + 2, false), sgr: null };
  if (next >= 0x20 && next <= 0x2f) {
    // A character set or similar: intermediates, then one final byte.
    let end = at + 1;
    while (end < text.length && text.charCodeAt(end) >= 0x20 && text.charCodeAt(end) <= 0x2f) {
      end += 1;
    }
    const final = text.charCodeAt(end);
    return { end: final >= 0x30 && final <= 0x7e ? end + 1 : end, sgr: null };
  }
  if (next >= 0x30 && next <= 0x7e) return { end: at + 2, sgr: null };
  return { end: at + 1, sgr: null };
}

/**
 * Lines of runs that each keep one style. A line redrawn with a carriage return reads as its last
 * state, as `plainOutput` does; nothing after the last newline makes no empty last line.
 */
export function parseAnsi(text: string): AnsiLine[] {
  const lines: AnsiLine[] = [];
  let line: AnsiRun[] = [];
  let style = PLAIN;
  let isRedrawn = false;

  const add = (chunk: string) => {
    if (chunk === '') return;
    if (isRedrawn) {
      line = [];
      isRedrawn = false;
    }
    const last = line[line.length - 1];
    if (last && isSame(last.style, style)) {
      line[line.length - 1] = { text: last.text + chunk, style: last.style };
    } else {
      line.push({ text: chunk, style });
    }
  };

  let at = 0;
  while (at < text.length) {
    let end = at;
    while (end < text.length && isOrdinary(text.charCodeAt(end))) end += 1;
    add(text.slice(at, end));
    if (end >= text.length) break;
    const code = text.charCodeAt(end);
    at = end + 1;
    if (code === LF) {
      lines.push(line);
      line = [];
      isRedrawn = false;
    } else if (code === CR) {
      if (text.charCodeAt(at) !== LF) isRedrawn = line.length > 0;
    } else if (code === BACKSPACE) {
      // Overstrike (`_\bx`, `x\bx`) reads as the letter written last.
      const last = line[line.length - 1];
      if (last && !isRedrawn) {
        const shorter = withoutLastCharacter(last.text);
        if (shorter) line[line.length - 1] = { text: shorter, style: last.style };
        else line.pop();
      }
    } else if (code === ESC || code === C1_CSI || code === C1_OSC || C1_STRINGS.has(code)) {
      let sequence: Sequence;
      if (code === ESC) sequence = readEscape(text, end);
      else if (code === C1_CSI) sequence = readCsi(text, at);
      else sequence = { end: readString(text, at, code === C1_OSC), sgr: null };
      if (sequence.sgr !== null) style = applySgr(style, sequence.sgr);
      at = sequence.end;
    }
    // Any other control character is dropped.
  }
  if (line.length > 0) lines.push(line);
  return lines;
}

/** The text alone, as a person would copy it off the screen. */
export function ansiPlainText(lines: readonly AnsiLine[]): string {
  return lines.map((line) => line.map((run) => run.text).join('')).join('\n');
}
